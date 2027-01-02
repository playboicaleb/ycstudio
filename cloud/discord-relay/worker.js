// The way from the web studio to the user's Mac, for `Conectar a Discord` in the browser: a browser can't join
// Discord's voice, so its sound goes to the Mac app, whose bot plays it (src/app/discord/bridge.rs). A Worker with one
// Durable Object a pair of devices; no database, nothing is kept but a code for ten minutes. Deployed by deploy.sh.
//
//   PUT  /code/<code>            the Mac offers its room's key under a short code (body: the key)
//   GET  /code/<code>            the browser takes it, once
//   WS   /room/<key>?as=mac      what one sends, the other gets
//   WS   /room/<key>?as=phone
//
// The key is 128 random bits made by the Mac: who has it is one of the two.
import { DurableObject } from "cloudflare:workers";

const CODE = /^\/code\/([A-HJ-NP-Z2-9]{8})$/;
const ROOM = /^\/room\/([0-9a-f]{32})$/;
const CODE_MS = 10 * 60 * 1000;
/// 50 ms of sound is 9 KB; nothing else is near it.
const MOST = 64 * 1024;
const cors = { "access-control-allow-origin": "*", "access-control-allow-methods": "GET, PUT", "cache-control": "no-store" };

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    if (request.method === "OPTIONS") return new Response(null, { headers: cors });
    const [, code] = CODE.exec(pathname) ?? [];
    const [, room] = ROOM.exec(pathname) ?? [];
    if (code) return env.PAIR.get(env.PAIR.idFromName(`code ${code}`)).fetch(request);
    if (room) return env.PAIR.get(env.PAIR.idFromName(`room ${room}`)).fetch(request);
    return new Response("Not found", { status: 404, headers: cors });
  },
};

export class Pair extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    // Answered without waking the object: an idle Mac costs nothing.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(request) {
    const url = new URL(request.url);
    return url.pathname.startsWith("/code/") ? this.code(request) : this.join(request, url.searchParams.get("as"));
  }

  async code(request) {
    const { storage } = this.ctx;
    if (request.method === "PUT") {
      const key = await request.text();
      if (!/^[0-9a-f]{32}$/.test(key)) return new Response("Bad key", { status: 400, headers: cors });
      await storage.put("key", key);
      await storage.setAlarm(Date.now() + CODE_MS);
      return new Response("ok", { headers: cors });
    }
    const key = await storage.get("key");
    await storage.deleteAlarm();
    await storage.deleteAll();
    return new Response(key ?? "No such code", { status: key ? 200 : 404, headers: cors });
  }

  async alarm() {
    await this.ctx.storage.deleteAll();
  }

  join(request, as) {
    if (as !== "mac" && as !== "phone") return new Response("Who?", { status: 400 });
    if (request.headers.get("upgrade") !== "websocket") return new Response("WebSocket only", { status: 426 });
    // One of each: a new one takes the place of the last.
    for (const old of this.ctx.getWebSockets(as)) {
      old.serializeAttachment({ replaced: true });
      old.close(4000, "replaced");
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server, [as]);
    server.serializeAttachment({ as });
    const other = as === "mac" ? "phone" : "mac";
    server.send(JSON.stringify({ [other]: this.present(other).length > 0 }));
    this.tell(other, JSON.stringify({ [as]: true }));
    return new Response(null, { status: 101, webSocket: client });
  }

  present(as) {
    return this.ctx.getWebSockets(as).filter((ws) => ws.readyState === 1 && !ws.deserializeAttachment()?.replaced);
  }

  tell(as, message) {
    for (const ws of this.present(as)) {
      try {
        ws.send(message);
      } catch {}
    }
  }

  webSocketMessage(ws, message) {
    if ((message.byteLength ?? message.length) > MOST) return ws.close(1009, "too big");
    const { as } = ws.deserializeAttachment() ?? {};
    if (as) this.tell(as === "mac" ? "phone" : "mac", message);
  }

  webSocketClose(ws) {
    const { as } = ws.deserializeAttachment() ?? {};
    ws.close();
    if (as) this.tell(as === "mac" ? "phone" : "mac", JSON.stringify({ [as]: false }));
  }

  webSocketError(ws) {
    this.webSocketClose(ws);
  }
}
