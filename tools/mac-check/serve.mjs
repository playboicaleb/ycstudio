// Copia local del sitio con la API de verdad y una base en memoria.
import {createHash} from "node:crypto";import {createServer} from "node:http";import {copyFileSync,mkdirSync,mkdtempSync,readFileSync,writeFileSync,existsSync} from "node:fs";import {join,extname} from "node:path";import {DatabaseSync} from "node:sqlite";import {pathToFileURL} from "node:url";
const repo=process.cwd()+"/cloud/",site=process.argv[2];
const dir=mkdtempSync("/tmp/yc-api-");mkdirSync(join(dir,"api"));writeFileSync(join(dir,"package.json"),'{"type":"module"}');copyFileSync(repo+"functions/_google.js",join(dir,"_google.js"));copyFileSync(repo+"functions/api/[[path]].js",join(dir,"api/path.js"));
const {onRequest}=await import(pathToFileURL(join(dir,"api/path.js")));
const db=new DatabaseSync(":memory:");db.exec("PRAGMA foreign_keys = ON");db.exec(readFileSync(repo+"schema.sql","utf8"));
const st=(sql,args=[])=>{const run=()=>{const s=db.prepare(sql);return{results:s.columns().length?s.all(...args):(s.run(...args),[]),meta:{}}};return{bind:(...a)=>st(sql,a),all:async()=>run(),run:async()=>run(),first:async()=>run().results[0]??null,now:run}};
const DB={prepare:st,batch:async l=>{db.exec("BEGIN");try{const o=l.map(s=>s.now());db.exec("COMMIT");return o}catch(e){db.exec("ROLLBACK");throw e}}};
const T={".html":"text/html",".js":"text/javascript",".wasm":"application/wasm",".json":"application/json",".css":"text/css"};
createServer(async(q,r)=>{try{const u=new URL(q.url,"http://localhost:8790");
 if(u.pathname.startsWith("/api/")){const b=[];for await(const c of q)b.push(c);const h={...q.headers};delete h.connection;delete h["content-length"];delete h["transfer-encoding"];delete h.host;
  const x=await onRequest({request:new Request(u,{method:q.method,headers:h,body:b.length?Buffer.concat(b):undefined}),env:{DB},params:{path:u.pathname.split("/").slice(2)},waitUntil(){}});
  const o=Object.fromEntries(x.headers);if(o["set-cookie"])o["set-cookie"]=o["set-cookie"].replace(/; *Secure/i,"");r.writeHead(x.status,o);r.end(Buffer.from(await x.arrayBuffer()));return}
 let f=join(site,decodeURIComponent(u.pathname));if(f.endsWith("/"))f+="index.html";if(!existsSync(f)){r.writeHead(404);r.end();return}
 const gz=f.endsWith(".gz");r.writeHead(200,{"content-type":gz?"application/octet-stream":T[extname(f)]||"application/octet-stream"});r.end(readFileSync(f))}catch(e){console.log(q.url,e.message);r.writeHead(500);r.end(String(e))}}).listen(8790);
