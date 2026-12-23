const cachePrefix = `neume-workbench-${self.registration.scope}-`;
const cacheName = `${cachePrefix}__BUILD_DIGEST__`;
const assets = ["./", "./index.html", "./workbench.css", "./workbench.js", "./compiler.js", "./mixer.js", "./midi.js", "./completions.js", "./launch.js", "./neume.svg", "./repository.js", "./first-loop.neu", "./echoes-and-room.neu", "./neume_web.wasm"];
const urls = new Set(assets.map(path => new URL(path, self.location.href).href));

self.addEventListener("install", event => {
  const freshAssets = assets.map(path => new Request(path, { cache: "reload" }));
  event.waitUntil(caches.open(cacheName).then(cache => cache.addAll(freshAssets)));
});

self.addEventListener("message", event => {
  if (event.data === "activate-update") event.waitUntil(self.skipWaiting());
});

self.addEventListener("activate", event => {
  event.waitUntil(caches.keys().then(names => Promise.all(
    names.filter(name => name.startsWith(cachePrefix) && name !== cacheName)
      .map(name => caches.delete(name)),
  )).then(() => self.clients.claim()));
});

self.addEventListener("fetch", event => {
  if (event.request.method !== "GET" || !urls.has(event.request.url)) return;
  event.respondWith(caches.open(cacheName).then(async cache =>
    await cache.match(event.request) ?? fetch(event.request)));
});
