// node cdp.mjs <shot.png|-> [js expression...]  — drives the dev WebView through remote debugging.
import { writeFileSync } from "node:fs";
const [out, ...code] = process.argv.slice(2);
const targets = await (await fetch("http://127.0.0.1:9222/json")).json();
let ws, id = 0;
const send = (method, params = {}) => new Promise((resolve) => {
  const mine = ++id;
  const on = (e) => { const m = JSON.parse(e.data); if (m.id === mine) { ws.removeEventListener("message", on); resolve(m.result); } };
  ws.addEventListener("message", on);
  ws.send(JSON.stringify({ id: mine, method, params }));
});
for (const target of targets.filter((t) => t.type === "page")) {
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  if ((await send("Runtime.evaluate", { expression: "innerWidth > 400", returnByValue: true })).result.value) break;
  ws.close();
}
for (const expression of code) {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  console.log(JSON.stringify(r.result?.value ?? r.exceptionDetails?.exception?.description ?? null));
  await new Promise((r) => setTimeout(r, 400));
}
if (out !== "-") writeFileSync(out, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
ws.close();
