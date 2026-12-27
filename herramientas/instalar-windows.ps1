# Instala (o actualiza) Sylvie en Windows con la ultima version publicada.
# En PowerShell:
#   irm https://raw.githubusercontent.com/gaboquirogaper/sylvie/main/herramientas/instalar-windows.ps1 | iex

& {
  $ErrorActionPreference = "Stop"
  $ProgressPreference = "SilentlyContinue"
  [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
  try {
    Write-Host "1) Buscando la ultima version..." -ForegroundColor Cyan
    $rel = Invoke-RestMethod "https://api.github.com/repos/gaboquirogaper/sylvie/releases/latest" -Headers @{ "User-Agent" = "sylvie" }
    $exe = $rel.assets | Where-Object { $_.name -like "*setup.exe" } | Select-Object -First 1
    if (-not $exe) { throw "La $($rel.tag_name) no tiene instalador de Windows." }

    Write-Host "2) Descargando $($exe.name)..." -ForegroundColor Cyan
    $archivo = Join-Path $env:TEMP $exe.name
    Invoke-WebRequest $exe.browser_download_url -OutFile $archivo -UseBasicParsing

    Write-Host "3) Instalando..." -ForegroundColor Cyan
    Get-Process -Name "sylvie" -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 1
    $p = Start-Process $archivo -ArgumentList "/S" -Wait -PassThru
    if ($p.ExitCode -ne 0) { Start-Process $archivo -Wait }

    $app = @("$env:LOCALAPPDATA\Sylvie\sylvie.exe", "$env:ProgramFiles\Sylvie\sylvie.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($app) { Start-Process $app; Write-Host "Listo: Sylvie $($rel.tag_name) instalada y abierta." -ForegroundColor Green }
    else { Write-Host "Instalada $($rel.tag_name). Abre 'Sylvie' desde el menu Inicio." -ForegroundColor Green }
  } catch {
    Write-Host "No se pudo: $($_.Exception.Message)" -ForegroundColor Red
  }
}
