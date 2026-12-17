# Structure Run desktop IPC acceptance

Run from the repository root on Windows with the frontend dependencies installed:

```powershell
node scripts/acceptance/structure-run-ipc.mjs --check-bundle
node scripts/acceptance/structure-run-ipc.mjs http://127.0.0.1:19327 D:/meow-ipc-scratch D:/meow-ipc-report.json
```

The first command checks only that the smoke test bundles with the production frontend IPC adapters. The second requires a **disposable native desktop instance**, built with the current frontend and Tauri backend, not a Vite browser tab. Give that instance a separate WebView2 profile and recent-case directory, expose its debugger on a loopback port, and leave it without an open case. Do not point the script at a running live workspace.

The scratch directory must already exist. The script creates a unique child workspace and one synthetic text file there. It opens and closes only its own case, and retains the workspace and JSON report for inspection. The current command generates its own source fixture and no longer takes an external evidence path.

The acceptance uses the same binary Protobuf requests and codecs as the frontend. It checks import acceptance and publication, catalog and preview bytes, plan replay, queued cancellation, retry and start, run pages, case reopen, and native event delivery. It also verifies that the nine retired Notebook and Ledger commands are unregistered both before import and after reopening the case. A bundle pass alone is not a desktop acceptance pass.

A reproducible test build from the repository root (with the native toolchain ready) is:

```powershell
$runDir = ".codex-tmp/meow-ipc-" + [Guid]::NewGuid().ToString("N")
$scratch = Join-Path (Get-Location).Path $runDir
New-Item -ItemType Directory -Path $scratch | Out-Null
$dist = Join-Path $scratch "dist"
pnpm --dir frontend build --outDir $dist
$index = Join-Path $dist "index.html"
$html = [IO.File]::ReadAllText($index)
[IO.File]::WriteAllText($index, $html.Replace("</head>", '<meta name="meow-ipc-acceptance" content="isolated"></head>'))
$env:TAURI_CONFIG = @{
  build = @{ frontendDist = "../../../$runDir/dist" }
  app = @{ windows = @(@{
    label = "main"
    title = "Isolated Structure IPC Acceptance"
    devtools = $true
    additionalBrowserArgs = "--remote-debugging-port=19327 --remote-debugging-address=127.0.0.1"
  }) }
} | ConvertTo-Json -Compress -Depth 8
$env:CARGO_TARGET_DIR = Join-Path $scratch "target"
cargo build --locked -p forensics-desktop --bin forensics-desktop --features tauri/custom-protocol
$env:FORENSICS_RECENT_CASES_DIR = Join-Path $scratch "recent"
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $scratch "webview"
```

Launch that binary with the test environment variables, then use the second
command above with the scratch directory. Reserve the app's default local MCP
port for the test if needed, rather than changing live app settings. The marker
above is required and belongs only in the scratch build, never the regular app.
Use a relative Tauri frontendDist path: an absolute Windows drive path can open
as a file URL instead of serving the embedded desktop app.
