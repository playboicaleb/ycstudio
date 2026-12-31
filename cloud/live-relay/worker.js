// Where the studios that have one song open meet (src/app/live/session.rs says what they tell each other). A Worker with
// one Durable Object a room; nothing is kept: a room is its open connections, and what has to outlive a nap of the
// object is attached to them. Deployed by deploy.sh.
//
//   WS   /room/<key>    the key is the song's (`GET songs/:id/room`), told only to who may edit it
//   GET  /here/<key>    who is in it
//
// The room's part is the order: a change is taken only if it was made on top of the newest one.
import { DurableObject } from "cloudflare:workers";

const PATH = /^\/(room|here)\/([0-9a-f]{32})$/;
const MOST = 900 * 1024;
const PEOPLE = 8;
/// A studio says something at least every 25 s; one that has been quiet this long is gone, whatever its socket says.
const GONE_MS = 70_000;
const COLORS = ["#6fd3ff", "#ffd84d", "#ff8fb1", "#5fe0b5", "#c5a1ff", "#ff9a4d", "#9fe06a", "#f2a6ff"];
const cors = { "access-control-allow-origin": "*", "cache-control": "no-store" };

export default {
  async fetch(request, env) {
    const [, , room] = PATH.exec(new URL(request.url).pathname) ?? [];
    if (!room) return new Response("Not found", { status: 404, headers: cors });
    return env.SONG.get(env.SONG.idFromName(room)).fetch(request);
  },
};

const text = new TextEncoder();
export function pack(head, body = new Uint8Array()) {
  const json = text.encode(JSON.stringify(head));
  const out = new Uint8Array(4 + json.length + body.length);
  new DataView(out.buffer).setUint32(0, json.length, true);
  out.set(json, 4);
  out.set(body, 4 + json.length);
  return out;
}
export function unpack(message) {
  const bytes = new Uint8Array(message);
  const end = 4 + new DataView(bytes.buffer).getUint32(0, true);
  return [JSON.parse(new TextDecoder().decode(bytes.subarray(4, end))), bytes.subarray(end)];
}

export class Song extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(request) {
    if (new URL(request.url).pathname.startsWith("/here/")) return Response.json({ here: this.ready().map(([, a]) => guest(a)) }, { headers: cors });
    if (request.headers.get("upgrade") !== "websocket") return new Response("WebSocket only", { status: 426, headers: cors });
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({ since: Date.now() });
    return new Response(null, { status: 101, webSocket: client });
  }

  // [socket, what is attached to it] of those who said hello, the longest here first.
  all() {
    return this.ctx.getWebSockets()
      .map((ws) => [ws, ws.deserializeAttachment()])
      .filter(([ws, a]) => ws.readyState === 1 && a?.id && !a.gone && Date.now() - Math.max(a.since, this.ctx.getWebSocketAutoResponseTimestamp(ws)?.getTime() ?? 0) < GONE_MS)
      .sort(([, a], [, b]) => a.id - b.id);
  }
  ready() {
    return this.all().filter(([, a]) => a.ready);
  }
  send(ws, head, body) {
    try {
      ws.send(pack(head, body));
    } catch {}
  }
  others(ws, head, body) {
    for (const [to] of this.all()) if (to !== ws) this.send(to, head, body);
  }
  // The room's session and its newest change: the same on everyone's connection.
  mark(session, rev) {
    for (const ws of this.ctx.getWebSockets()) {
      const a = ws.deserializeAttachment();
      if (a?.id && !a.gone) ws.serializeAttachment({ ...a, session, rev });
    }
  }
  tellHere() {
    const all = this.all();
    const here = all.filter(([, a]) => a.ready).map(([, a]) => guest(a));
    for (const [ws] of all) this.send(ws, { t: "here", here, coming: all.length - here.length });
  }
  // Has one who has the song give it to `id`; with nobody left who does, `id`'s own is the song.
  ask(ws, a) {
    const from = this.ready().filter(([to]) => to !== ws);
    const tries = a.tries ?? 0;
    if (!from.length) {
      ws.serializeAttachment({ ...a, ready: true });
      this.send(ws, { t: "alone", rev: a.rev });
      return this.tellHere();
    }
    ws.serializeAttachment({ ...a, tries: tries + 1 });
    this.send(from[tries % from.length][0], { t: "want", to: a.id, rev: a.rev });
  }

  webSocketMessage(ws, message) {
    if (typeof message === "string") return;
    if (message.byteLength > MOST) return ws.close(1009, "too big");
    let head, body;
    try {
      [head, body] = unpack(message);
    } catch {
      return ws.close(1003, "what?");
    }
    const a = ws.deserializeAttachment();
    if (head.t === "hello") return this.hello(ws, a, head);
    if (!a.id || a.gone) return;
    // Heard, as a ping is.
    if (Date.now() - a.since > 20_000) ws.serializeAttachment(Object.assign(a, { since: Date.now() }));
    if (head.t === "op") {
      if (!a.ready || head.base !== a.rev) return this.send(ws, { t: "no", n: head.n });
      this.mark(a.session, a.rev + 1);
      this.send(ws, { t: "ack", n: head.n, rev: a.rev + 1 });
      this.others(ws, { t: "op", rev: a.rev + 1, by: a.id, about: head.about }, body);
    } else if (head.t === "state") {
      const to = this.all().find(([, b]) => b.id === head.to && !b.ready);
      if (to) this.send(to[0], head, body);
    } else if (head.t === "ready") {
      if (!a.ready) ws.serializeAttachment({ ...a, ready: true });
      this.tellHere();
    } else if (head.t === "again") {
      const back = { ...a, ready: false };
      ws.serializeAttachment(back);
      this.ask(ws, back);
    } else if (head.t === "bye") {
      ws.serializeAttachment({ ...a, gone: true });
      this.send(ws, { t: "bye", alone: this.ready().length === 0 });
      this.left();
    } else if (["at", "need", "have"].includes(head.t)) this.others(ws, { ...head, by: a.id });
  }

  hello(ws, a, { client, name, device }) {
    const cut = (s, most) => String(s ?? "").slice(0, most);
    // The same studio, back on another connection.
    for (const [old, b] of this.all()) {
      if (b.client !== client || old === ws) continue;
      old.serializeAttachment({ ...b, gone: true });
      old.close(4000, "replaced");
    }
    const all = this.all();
    if (all.length >= PEOPLE) return ws.close(4001, "full");
    const session = all[0]?.[1].session ?? [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, "0")).join("");
    const rev = all[0]?.[1].rev ?? 0;
    const used = all.map(([, b]) => b.color);
    const me = { client: cut(client, 64), name: cut(name, 40), device: cut(device, 40), since: Date.now(), session, rev };
    me.id = Math.max(0, ...all.map(([, b]) => b.id)) + 1;
    me.color = COLORS.find((c) => !used.includes(c)) ?? COLORS[me.id % COLORS.length];
    me.ready = !all.length;
    ws.serializeAttachment(me);
    this.send(ws, { t: "hi", id: me.id, session, rev, state: !me.ready });
    if (!me.ready) this.ask(ws, me);
    this.tellHere();
  }

  // Somebody went: who waited for the song from them asks another.
  left() {
    for (const [ws, a] of this.all()) if (!a.ready) this.ask(ws, a);
    this.tellHere();
  }
  webSocketClose(ws) {
    const a = ws.deserializeAttachment();
    ws.close();
    if (a?.id && !a.gone) {
      ws.serializeAttachment({ ...a, gone: true });
      this.left();
    }
  }
  webSocketError(ws) {
    this.webSocketClose(ws);
  }
}

const guest = ({ id, name, device, color }) => ({ id, name, device, color });
