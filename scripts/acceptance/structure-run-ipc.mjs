import assert from "node:assert/strict";
import { mkdir, mkdtemp, realpath, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const frontend = fileURLToPath(new URL("../../frontend/", import.meta.url));
const require = createRequire(join(frontend, "package.json"));
// Use the frontend's installed bundler; do not create a second client or codec.
const { build } = createRequire(require.resolve("vite"))("esbuild");
const bundle = await build({
  entryPoints: [
    fileURLToPath(
      new URL(
        "../../frontend/tests/acceptance/structure-run-ipc.ts",
        import.meta.url,
      ),
    ),
  ],
  absWorkingDir: frontend,
  alias: { "@": join(frontend, "src") },
  define: { "import.meta.env.DEV": "false", "import.meta.hot": "undefined" },
  bundle: true,
  write: false,
  platform: "browser",
  format: "iife",
  globalName: "__meowStructureIpcAcceptance",
});
if (process.argv.length === 3 && process.argv[2] === "--check-bundle") {
  console.log("Structure acceptance bundled with the production IPC adapters");
  process.exit(0);
}

const [endpoint, caseParent, reportPath] = process.argv.slice(2);
assert.ok(
  process.argv.length === 5 && endpoint && caseParent && reportPath,
  "Usage: node scripts/acceptance/structure-run-ipc.mjs http://127.0.0.1:PORT EXISTING_SCRATCH_DIR REPORT.json",
);
const debuggerUrl = new URL(endpoint);
assert.equal(
  debuggerUrl.protocol,
  "http:",
  "Use the local HTTP debugger endpoint",
);
assert.equal(
  debuggerUrl.hostname,
  "127.0.0.1",
  "Use an isolated loopback WebView debugger",
);
assert.ok(
  !debuggerUrl.username && !debuggerUrl.password,
  "Debugger credentials not supported",
);
const res = await fetch(new URL("/json/list", debuggerUrl), {
  signal: AbortSignal.timeout(3000),
});
assert.ok(res.ok, "Could not list debugging targets");
const targets = (await res.json()).filter(
  (target) =>
    target.type === "page" &&
    [
      "http://tauri.localhost",
      "https://tauri.localhost",
      "tauri://localhost",
    ].some(
      (origin) => target.url === origin || target.url.startsWith(origin + "/"),
    ),
);
assert.equal(
  targets.length,
  1,
  "Run a single isolated production Tauri WebView",
);
const page = targets[0];
const ws = new URL(page.webSocketDebuggerUrl);
assert.equal(ws.protocol, "ws:");
assert.equal(
  ws.host,
  debuggerUrl.host,
  "Debugger must stay on the requested loopback endpoint",
);

const workspace = await mkdtemp(
  join(await realpath(caseParent), "structure-ipc-"),
);
const sourcePath = join(workspace, "evidence");
const fileName = "acceptance-note.txt";
const content = "Meow structure IPC synthetic evidence";
await mkdir(sourcePath);
await writeFile(join(sourcePath, fileName), content, { flag: "wx" });
const payload = {
  workspace,
  sourcePath,
  caseName: "Structure IPC acceptance",
  caseRoot: join(workspace, "Structure IPC acceptance"),
  fileName,
  content,
};

let deadline;
const socket = new WebSocket(ws);
try {
  const result = await new Promise((resolve, reject) => {
    deadline = setTimeout(
      () => reject(new Error("Real Tauri IPC acceptance timed out")),
      150000,
    );
    socket.addEventListener("close", () =>
      reject(new Error("The isolated WebView debugger closed")),
    );
    socket.addEventListener("error", reject);
    socket.addEventListener("message", (event) => {
      const message = JSON.parse(event.data);
      if (message.id === 1)
        message.error ? reject(message.error) : resolve(message.result);
    });
    socket.addEventListener(
      "open",
      () => {
        socket.send(
          JSON.stringify({
            id: 1,
            method: "Runtime.evaluate",
            params: {
              expression:
                bundle.outputFiles[0].text +
                "\n__meowStructureIpcAcceptance.accept(" +
                JSON.stringify(payload) +
                ")",
              awaitPromise: true,
              returnByValue: true,
            },
          }),
        );
      },
      { once: true },
    );
  });
  const report = result.exceptionDetails
    ? { status: "failed", exception: result.exceptionDetails }
    : result.result.value;
  await writeFile(reportPath, JSON.stringify(report, null, 2), { flag: "wx" });
  assert.equal(report?.status, "passed", JSON.stringify(report));
  console.log(
    "Real Tauri IPC acceptance passed: " + report.checkpoints.join(", "),
  );
} catch (error) {
  if (error instanceof Error) throw error;
  throw new Error(JSON.stringify(error));
} finally {
  clearTimeout(deadline);
  socket.close();
}
