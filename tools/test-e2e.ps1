$ErrorActionPreference = "Stop"
$cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
$cargoPath = $null
if ($cargoCommand) { $cargoPath = $cargoCommand.Source }
if (-not $cargoPath) {
  $candidate = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
  if (Test-Path -LiteralPath $candidate) { $cargoPath = $candidate }
}
if (-not $cargoPath) { throw "Cargo is required. Install Rust with rustup and add .cargo\bin to PATH." }

$env:VITE_E2E = "1"
if ($env:TB_SKIP_E2E_BUILD -ne "1") {
  npm run build
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  & $cargoPath build --manifest-path src-tauri/Cargo.toml --features webdriver-tests
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$viteScript = Join-Path $root "node_modules\vite\bin\vite.js"
$nodePath = (Get-Command node).Source
$viteLog = Join-Path $env:TEMP "terminal-buddy-vite-e2e.log"
$viteError = Join-Path $env:TEMP "terminal-buddy-vite-e2e-error.log"
$viteProcess = Start-Process -FilePath $nodePath -ArgumentList @($viteScript, "--host", "127.0.0.1", "--port", "1420", "--strictPort") -WorkingDirectory $root -WindowStyle Hidden -PassThru -RedirectStandardOutput $viteLog -RedirectStandardError $viteError
try {
  $serverReady = $false
  for ($attempt = 0; $attempt -lt 30; $attempt++) {
    $client = [System.Net.Sockets.TcpClient]::new()
    try {
      $connect = $client.BeginConnect("127.0.0.1", 1420, $null, $null)
      if ($connect.AsyncWaitHandle.WaitOne(500)) { $client.EndConnect($connect); $serverReady = $true; break }
    } catch { }
    finally { $client.Close() }
    Start-Sleep -Seconds 1
  }
  if (-not $serverReady) { Get-Content $viteLog,$viteError -ErrorAction SilentlyContinue; throw "Vite did not become ready at http://127.0.0.1:1420/." }
  npm exec -- wdio run wdio.conf.mjs
  exit $LASTEXITCODE
} finally {
  if ($viteProcess -and -not $viteProcess.HasExited) { Stop-Process -Id $viteProcess.Id -Force }
  Remove-Item Env:VITE_E2E -ErrorAction SilentlyContinue
}
