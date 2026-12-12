# Instala a versão compilada (target\release\toon-index.exe) no lugar da que está no PC e deixa os
# atalhos apontando para ela: área de trabalho, Menu Iniciar e a abertura com o Windows.
# Uso: powershell -ExecutionPolicy Bypass -File scripts\install.ps1
# O app aberto é fechado e aberto de novo (na bandeja, como ao ligar o PC).

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$built = Join-Path $root 'target\release\toon-index.exe'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Toon Index'
$exe = Join-Path $dir 'toon-index.exe'
if (-not (Test-Path $built)) { throw "Compile antes: cargo build --release ($built não existe)." }

New-Item -ItemType Directory -Force $dir | Out-Null
Get-Process toon-index -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2
# O Windows segura o executável por um tempo depois de fechado: o antigo é renomeado, não apagado.
$old = Join-Path $dir 'toon-index.old.exe'
Remove-Item $old -Force -ErrorAction SilentlyContinue
if (Test-Path $exe) { Rename-Item $exe 'toon-index.old.exe' }
Copy-Item $built $exe
# O app do celular mais novo (node scripts/phone-release.mjs), que o PC oferece aos celulares.
$phone = Join-Path $root 'mobile\build'
if (Test-Path (Join-Path $phone 'MangaIndex.json')) {
  New-Item -ItemType Directory -Force (Join-Path $dir 'phone') | Out-Null
  Copy-Item (Join-Path $phone 'MangaIndex.apk'), (Join-Path $phone 'MangaIndex.json') (Join-Path $dir 'phone') -Force
}

$shell = New-Object -ComObject WScript.Shell
$links = @(
  (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Toon Index.lnk'),
  (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Toon Index.lnk')
)
# O atalho "Electron" do Menu Iniciar (de quando a versão em Electron era a principal) também abre esta.
$electron = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Electron.lnk'
if (Test-Path $electron) { $links += $electron }
foreach ($path in $links) {
  $link = $shell.CreateShortcut($path)
  $link.TargetPath = $exe
  $link.Arguments = ''
  $link.WorkingDirectory = $dir
  $link.IconLocation = "$exe,0"
  $link.Description = 'Toon Index'
  $link.Save()
}
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Toon Index' -Value "`"$exe`" --minimized"

Start-Process $exe -ArgumentList '--minimized'
$version = (Get-Item $exe).LastWriteTime
Write-Output "Toon Index instalado ($version); atalhos e abertura com o Windows apontam para $exe."
