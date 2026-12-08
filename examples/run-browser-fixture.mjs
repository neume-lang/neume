import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const MAX_REPORT_BYTES = 16 * 1024;

export async function runBrowserFixture(browserPath, pages, browserFlags = []) {
  const { promise: result, resolve: finish, reject: fail } = Promise.withResolvers();
  const server = createServer(async (request, response) => {
    if (request.method === "POST" && request.url === "/result") {
      try {
        const chunks = [];
        let length = 0;
        for await (const chunk of request) {
          length += chunk.length;
          if (length > MAX_REPORT_BYTES) throw new Error("Fixture report exceeds its size limit");
          chunks.push(chunk);
        }
        const report = JSON.parse(Buffer.concat(chunks, length).toString("utf8"));
        response.writeHead(204).end();
        finish(report);
      } catch (error) {
        response.writeHead(400).end();
        fail(error);
      }
      return;
    }
    const page = request.method === "GET" && pages.get(request.url);
    if (page) {
      response.writeHead(200, { "Content-Type": page.type }).end(page.content);
    } else {
      response.writeHead(404).end();
    }
  });

  const profile = await mkdtemp(join(tmpdir(), "neume-browser-fixture-"));
  let browser;
  let timeout;
  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const url = `http://127.0.0.1:${server.address().port}/`;
    browser = spawn(browserPath, [
      "--headless", "--disable-gpu", "--disable-background-networking", "--disable-component-update",
      "--no-first-run", `--user-data-dir=${profile}`, ...browserFlags, url,
    ], { stdio: ["ignore", "ignore", "inherit"] });
    browser.once("error", fail);
    browser.once("exit", (code, signal) => {
      fail(new Error(`Browser exited before reporting a result (${code ?? signal})`));
    });
    timeout = setTimeout(() => fail(new Error("Browser fixture timed out")), 30_000);
    const report = await result;
    if (report?.ok !== true) throw new Error(report?.error ?? "Browser fixture failed");
    return report;
  } finally {
    clearTimeout(timeout);
    server.close();
    server.closeAllConnections();
    if (browser?.pid !== undefined && browser.exitCode === null && browser.signalCode === null) {
      const exited = once(browser, "exit");
      const forceExit = setTimeout(() => browser.kill("SIGKILL"), 2000).unref();
      browser.kill();
      await exited;
      clearTimeout(forceExit);
    }
    // Chromium helper processes can still be closing files after the parent exits.
    await rm(profile, { recursive: true, force: true, maxRetries: 8, retryDelay: 100 });
  }
}
