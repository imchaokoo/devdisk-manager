# Read-only. The drive name and volume identifier are data, never commands.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$items = @(Get-Volume | Where-Object {
    $_.FileSystemLabel -in 'DevMac', 'DevWin', 'Shared' -and
    [string]$_.DriveLetter -match '^[A-Za-z]$'
} | ForEach-Object {
    $volume = $_
    $letter = [string]$volume.DriveLetter
    $part = Get-Partition -DriveLetter $letter
    $disk = Get-Disk -Number $part.DiskNumber
    $bus = [string]$disk.BusType
    $allowed = $letter -match '^[D-Z]$' -and $bus -in 'USB', 'NVMe' -and
        $false -eq $disk.IsSystem -and $false -eq $disk.IsBoot -and
        $false -eq $disk.IsReadOnly -and $false -eq $disk.IsOffline -and
        $false -eq $part.IsReadOnly -and $false -eq $part.IsOffline
    [PSCustomObject]@{
        label = [string]$volume.FileSystemLabel
        mount = $letter + ':\'
        device = 'Disk ' + $disk.Number + ' Partition ' + $part.PartitionNumber
        identity = [string]$volume.UniqueId
        filesystem = [string]$volume.FileSystem
        bus = $bus
        bytes = [uint64]$volume.Size
        eligible = [bool]$allowed
    }
})
ConvertTo-Json -InputObject $items -Compress
