import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { runBrowserFixture } from "../run-browser-fixture.mjs";

const [, , browser, directory] = process.argv;
if (!browser || !directory) {
  console.error("usage: node examples/workbench/run.mjs CHROMIUM STAGED_WORKBENCH");
  process.exit(2);
}
const mime = {
  "index.html": "text/html",
  "first-loop.neu": "text/plain",
  "echoes-and-room.neu": "text/plain",
  "workbench.css": "text/css",
  "neume_web.wasm": "application/wasm",
  "neume.svg": "image/svg+xml",
};
const pages = new Map();
const shell = '<!doctype html><meta charset="utf-8"><title>Workbench fixture</title>'
  + '<iframe id="workbench" src="/workbench/" allow="autoplay"></iframe>'
  + '<script type="module" src="/check.js"></script>';
pages.set("/", { type: "text/html", content: shell });
pages.set("/check.js", { type: "text/javascript", content: await readFile(new URL("./check.js", import.meta.url)) });
for (const file of ["index.html", "first-loop.neu", "echoes-and-room.neu", "workbench.css", "workbench.js",
  "compiler.js", "mixer.js", "midi.js", "completions.js", "launch.js", "neume.svg", "neume_web.wasm", "repository.js", "offline.js"]) {
  pages.set(`/workbench/${file}`, {
    type: mime[file] ?? "text/javascript",
    content: await readFile(join(directory, file)),
  });
}
pages.set("/workbench/", pages.get("/workbench/index.html"));

let offline = false;
const report = await runBrowserFixture(browser, {
  get(path) {
    if (path === "/update-workbench") {
      const page = pages.get("/workbench/index.html");
      const replacement = { ...page, content: page.content.toString().replace("<body>", '<body data-fixture-updated="true">') };
      pages.set("/workbench/", replacement);
      pages.set("/workbench/index.html", replacement);
      const worker = pages.get("/workbench/offline.js");
      pages.set("/workbench/offline.js", {
        ...worker, content: worker.content.toString().replace("${cachePrefix}", "${cachePrefix}fixture-update-"),
      });
      return { type: "text/plain", content: "updated" };
    }
    if (path === "/disable-workbench-network") {
      offline = true;
      return { type: "text/plain", content: "offline" };
    }
    return offline && path.startsWith("/workbench/") ? undefined : pages.get(path);
  },
}, ["--mute-audio", "--autoplay-policy=no-user-gesture-required"]);
console.log(JSON.stringify(report));
