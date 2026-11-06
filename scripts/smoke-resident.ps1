# Residency smoke: closing the window hides Aether in the tray, a second launch reuses the running
# instance and shows its window, and `--quit` ends it with exit code 0.
#
# It is the same run as `npm run smoke:app` (one synthetic profile, AETHER_OFFLINE=1, nothing of the
# real data touched), so the isolation lives in one tested place: scripts/smoke-app.mjs.
# The second launches match the running instance by app identifier, which no profile redirection
# changes. That is why the runner refuses to start while port 47821 is taken: if your own Aether is
# open, close it first and nothing is sent to it.
#
# -Toast also checks the native notification: a permission request nobody answers must end in one toast recorded in the
# audit log. It takes about four minutes and shows one real notification on this screen.
#
# Usage: powershell -File scripts/smoke-resident.ps1 [-NoBuild] [-Toast]
param([switch]$NoBuild, [switch]$Toast)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
$arguments = @('scripts/smoke-app.mjs')
if ($NoBuild) { $arguments += '--no-build' }
if ($Toast) { $arguments += '--toast' }
& node @arguments
exit $LASTEXITCODE
