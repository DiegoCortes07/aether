<#
.SYNOPSIS
    Compila Aether (Agent Radar) en modo release, actualiza el ejecutable
    y el acceso directo del escritorio, y opcionalmente reinicia la app.

.PARAMETER NoLaunch
    No inicia la aplicación tras completar la compilación y actualización.

.PARAMETER RunTests
    Ejecuta la suite de pruebas unitarias antes de compilar.
#>
param(
    [switch]$NoLaunch,
    [switch]$RunTests
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $repoRoot

Write-Host "==========================================" -ForegroundColor Cyan
Write-Host "  Recompilando Aether (Agent Radar)...   " -ForegroundColor Cyan
Write-Host "==========================================" -ForegroundColor Cyan

# 1. Tests opcionales
if ($RunTests) {
    Write-Host "`n[1/4] Ejecutando pruebas unitarias de la interfaz..." -ForegroundColor Yellow
    $testFiles = (Get-ChildItem "$repoRoot\ui\*.test.cjs").FullName
    & node --test $testFiles
    if ($LASTEXITCODE -ne 0) {
        Write-Error "Las pruebas unitarias fallaron. Abortando compilación."
        exit 1
    }
    Write-Host "Pruebas pasadas exitosamente." -ForegroundColor Green
} else {
    Write-Host "`n[1/4] Omitiendo tests previos (usa -RunTests si deseas ejecutarlos)." -ForegroundColor DarkGray
}

# 2. Compilación en modo release
Write-Host "`n[2/4] Compilando binario optimizado con Cargo (Tauri)..." -ForegroundColor Yellow
$tauriDir = Join-Path $repoRoot "src-tauri"
Push-Location $tauriDir
try {
    & cargo build --release
    if ($LASTEXITCODE -ne 0) {
        Write-Error "La compilación con Cargo falló con código de salida $LASTEXITCODE."
        exit 1
    }
} finally {
    Pop-Location
}
Write-Host "Compilación completada sin errores." -ForegroundColor Green

# 3. Rutas y copia de seguridad
Write-Host "`n[3/4] Actualizando ejecutable de producción..." -ForegroundColor Yellow
$sourceExe = Join-Path $repoRoot "src-tauri\target\release\agent-radar.exe"
$destDir   = Join-Path $repoRoot "src-tauri\target\release-build\release"
$destExe   = Join-Path $destDir "agent-radar.exe"

if (-not (Test-Path $sourceExe)) {
    Write-Error "No se encontró el ejecutable compilado en $sourceExe."
    exit 1
}

# Detener proceso actual si está corriendo para desbloquear el archivo
$running = Get-Process agent-radar -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Cerrando instancia actual de agent-radar (PID: $($running.Id -join ', '))..." -ForegroundColor Yellow
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    $running | Wait-Process -Timeout 5 -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1
}

# Guardar copia de seguridad del ejecutable anterior
if (Test-Path $destExe) {
    $backupDir = Join-Path $repoRoot ".tmp\radar-desktop-update"
    New-Item -ItemType Directory -Force -Path $backupDir | Out-Null
    $timestamp = (Get-Date).ToString("yyyyMMdd-HHmmss")
    $backupFile = Join-Path $backupDir "agent-radar-$timestamp.exe"
    Copy-Item $destExe $backupFile -Force
    Write-Host "Copia de seguridad guardada en: $backupFile" -ForegroundColor DarkGray
}

# Copiar el nuevo binario
New-Item -ItemType Directory -Force -Path $destDir | Out-Null
Copy-Item $sourceExe $destExe -Force
Write-Host "Ejecutable actualizado en: $destExe" -ForegroundColor Green

# 4. Actualizar o crear acceso directo en el escritorio
Write-Host "`n[4/4] Verificando acceso directo en el escritorio..." -ForegroundColor Yellow
$desktopLocations = @(
    [Environment]::GetFolderPath('Desktop'),
    (Join-Path $HOME "Desktop"),
    (Join-Path $HOME "OneDrive\Escritorio"),
    (Join-Path $HOME "OneDrive\Desktop")
) | Where-Object { Test-Path $_ } | Select-Object -Unique

$ws = New-Object -ComObject WScript.Shell
$iconPath = Join-Path $repoRoot "src-tauri\icons\icon.ico"
$updatedShortcuts = 0

foreach ($desktop in $desktopLocations) {
    $shortcutPath = Join-Path $desktop "Aether.lnk"
    $shortcut = $ws.CreateShortcut($shortcutPath)
    $shortcut.TargetPath = $destExe
    $shortcut.WorkingDirectory = $repoRoot
    $shortcut.Description = "Aether (Agent Radar) - Monitor en tiempo real de agentes IA"
    if (Test-Path $iconPath) {
        $shortcut.IconLocation = "$iconPath,0"
    }
    $shortcut.Save()
    Write-Host "Acceso directo actualizado: $shortcutPath" -ForegroundColor Green
    $updatedShortcuts++
}

if ($updatedShortcuts -eq 0) {
    Write-Warning "No se pudo detectar ninguna carpeta de Escritorio conocida para crear el acceso directo."
}

# 5. Iniciar la aplicación
if (-not $NoLaunch) {
    Write-Host "`nIniciando Aether..." -ForegroundColor Cyan
    Start-Process $destExe -WorkingDirectory $repoRoot
    Write-Host "Aether está en ejecución." -ForegroundColor Green
} else {
    Write-Host "`nOmitiendo inicio automático (-NoLaunch especificado)." -ForegroundColor DarkGray
}

Write-Host "`n¡Proceso completado exitosamente!" -ForegroundColor Green
