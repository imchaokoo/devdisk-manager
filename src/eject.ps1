# Compiled into the host executable. No shell program is loaded from the SSD.
$ErrorActionPreference = 'Stop'
$letter = $env:DEVDISK_LETTER
if ($letter -notmatch '^[A-Za-z]$') { throw 'Invalid drive letter' }
$partition = Get-Partition -DriveLetter $letter
$disk = Get-Disk -Number $partition.DiskNumber
if ($disk.IsSystem -or $disk.IsBoot -or $disk.BusType -ne 'USB' -or $disk.IsOffline) {
    throw 'Only online, non-system USB disks can be requested here. Use Safely Remove Hardware for other devices.'
}
$drive = $letter + ':'
$marker = Get-Content -LiteralPath ($drive + '\DevDisk\devdisk.json') -Raw | ConvertFrom-Json
if ($marker.diskId -cne $env:DEVDISK_ID) { throw 'Disk changed' }
$shell = New-Object -ComObject Shell.Application
$device = $shell.Namespace(17).ParseName($drive)
if ($null -eq $device) { throw 'Missing Windows shell object' }
$device.InvokeVerb('Eject')
for ($i = 0; $i -lt 12; $i++) {
    Start-Sleep -Seconds 1
    $remaining = @(Get-Disk | Where-Object { $_.Number -eq $disk.Number })
    if ($remaining.Count -eq 0 -and -not (Test-Path -LiteralPath ($drive + '\'))) { exit 0 }
}
throw 'Still connected or in use. Do not unplug.'
