<#
Abre el panel de administración de un Folio Cloud en el navegador de este PC, por SSH: el panel no está abierto ni a
internet ni a la red de casa. Pide la contraseña del servidor. Para cerrarlo, Ctrl+C o cerrar esta ventana.

    pwsh -NoProfile -File tools\windows\cloud-panel.ps1 usuario@192.168.1.20
    ... -Puerto 23652   # el de pruebas
#>
param(
    [Parameter(Mandatory)][string]$Servidor,
    [ValidateRange(1, 65535)][int]$Puerto = 23651,
    [ValidateRange(1, 65535)][int]$PuertoSsh = 22
)
$ErrorActionPreference = 'Stop'
if ($Servidor.StartsWith('-')) { throw 'El servidor se escribe así: usuario@192.168.1.20' }
if (-not (Get-Command ssh -ErrorAction SilentlyContinue)) { throw 'Falta el cliente OpenSSH: Configuración › Sistema › Características opcionales.' }

# El navegador, en cuanto el túnel conteste.
$abrir = Start-Job -ArgumentList $Puerto {
    param($p)
    foreach ($i in 1..600) {
        Start-Sleep -Milliseconds 500
        $c = [Net.Sockets.TcpClient]::new()
        try { $c.Connect('127.0.0.1', $p); Start-Process "http://localhost:$p"; return } catch { } finally { $c.Dispose() }
    }
}
try {
    Write-Host "El panel se abrirá en http://localhost:$Puerto. Deja esta ventana abierta mientras lo uses."
    ssh -N -o ExitOnForwardFailure=yes -p $PuertoSsh -L "127.0.0.1:${Puerto}:127.0.0.1:${Puerto}" $Servidor
    if ($LASTEXITCODE -ne 0) { throw "SSH se ha cerrado ($LASTEXITCODE). El motivo está justo encima." }
} finally {
    Stop-Job $abrir -ErrorAction SilentlyContinue
    Remove-Job $abrir -Force -ErrorAction SilentlyContinue
}
