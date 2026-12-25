# Installe l'assistant vocal dans %LOCALAPPDATA%\mains-libres (sans droits admin, relançable).
$ErrorActionPreference = 'Stop'
$venv = Join-Path $env:LOCALAPPDATA 'mains-libres\venv'
$python = Join-Path $venv 'Scripts\python.exe'

if (-not (Test-Path $python)) {
    if (-not (Get-Command py -ErrorAction SilentlyContinue)) {
        throw 'Python 3.10 ou plus est requis : https://www.python.org/downloads/'
    }
    py -3 -c "import sys; sys.exit(sys.version_info < (3, 10))"
    if ($LASTEXITCODE) { throw 'Python 3.10 ou plus est requis.' }
    py -3 -m venv $venv
    if ($LASTEXITCODE) { throw "Création de l'environnement impossible." }
}
& $python -m pip install --quiet --upgrade -r (Join-Path $PSScriptRoot 'oreille\requirements.txt')
if ($LASTEXITCODE) { throw 'Installation des dépendances impossible.' }
Write-Host 'Prêt. Dans Claude : /mains-libres'
