<#
.SYNOPSIS
  Screenshot every page of the Irori that is running on this Windows desktop,
  with its real library, to take an inventory of how it looks.

.DESCRIPTION
  Walks Irori through its irori:// links (each one is handed to the running
  Irori, which comes to the front) and saves the window as a PNG per page:
  library, downloads, stores tabs, stats, every settings section, a game page
  per store, and Big Picture. It ends back on the library.

  Leave the mouse and keyboard alone while it runs: it captures what is on
  screen.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File website\scripts\screenshots\inventory.ps1

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File inventory.ps1 -Out C:\shots -Delay 4 -Games steam/620,gog/1207658924
#>
param(
  # Folder for the PNGs.
  [string]$Out = (Join-Path (Get-Location) ("irori-inventory-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))),
  # Seconds to let each page (and its art) settle before capturing.
  [double]$Delay = 2.5,
  # Game pages to capture as <runner>/<app>. By default: the first installed
  # game of each store, and the first game that isn't installed.
  [string[]]$Games
)
$ErrorActionPreference = 'Stop'

# The main instance is the oldest; forwarders and `--wait` helpers come later.
$irori = Get-Process irori -ErrorAction SilentlyContinue | Where-Object Path | Sort-Object StartTime | Select-Object -First 1
if (-not $irori) { Write-Error "Irori isn't running. Open it, then run this again."; exit 1 }
$exe = $irori.Path
New-Item -ItemType Directory -Force -Path $Out | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class IroriWin {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out RECT rect, int size);
}
'@
# Per-monitor DPI aware, so window bounds and screen pixels agree on scaled displays.
[void][IroriWin]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))

if (-not $Games) {
  # `irori list` prints the store's display name; links take its id.
  $runnerIds = @{ Epic = 'epic'; GOG = 'gog'; Amazon = 'amazon'; ZOOM = 'zoom'; 'itch.io' = 'itch'; Xbox = 'xbox'
    Steam = 'steam'; Other = 'sideload'; Emulated = 'emulation'; RomM = 'romm'; Launchers = 'launchers'; Recomp = 'recomp' }
  function Get-GameIds([string]$file, [string[]]$listArgs) {
    Start-Process $exe -ArgumentList $listArgs -Wait -NoNewWindow -RedirectStandardOutput $file
    # shortcut: splits columns on whitespace, so an app id with a space is cut short; pass -Games for those.
    Get-Content $file | Where-Object { $_.Trim() } | ForEach-Object { $cols = -split $_; "$($runnerIds[$cols[0]])/$($cols[1])" }
  }
  $all = @(Get-GameIds (Join-Path $Out 'games.txt') 'list')
  $installed = @(Get-GameIds (Join-Path $Out 'games-installed.txt') 'list', '--installed')
  $Games = @($installed | Group-Object { $_.Split('/')[0] } | ForEach-Object { $_.Group[0] }) +
    @($all | Where-Object { $installed -notcontains $_ } | Select-Object -First 1)
}

# Wine Manager, the Performance HUD and the Wine and Replay defaults tabs don't exist on Windows.
# `cleanup` is Storage's second tab.
$settings = 'general/basics', 'general/window', 'general/downloads', 'general/integrations', 'controller',
  'game-defaults/performance', 'game-defaults/gpu', 'game-defaults/launch', 'appearance', 'storage', 'cleanup',
  'advanced/artwork', 'advanced/compat', 'advanced/imports', 'backup/saves', 'backup/library', 'backup/sync',
  'logs', 'about'
$links = @('library', 'downloads', 'stores/stores', 'stores/deals', 'stores/recomp', 'stats', 'stats/year',
  'accounts', 'emulators') +
  ($settings | ForEach-Object { "settings/$_" }) +
  ($Games | Where-Object { $_ } | ForEach-Object { $runner, $app = $_ -split '/', 2; "game/$runner/$([uri]::EscapeDataString($app))" }) +
  'bigpicture'

function Open-Link($link) {
  Start-Process $exe -ArgumentList "irori://$link" -Wait
  Start-Sleep -Seconds $Delay
}

$i = 0
$lastHash = $null
foreach ($link in $links) {
  $i++
  Open-Link $link
  $hwnd = (Get-Process -Id $irori.Id).MainWindowHandle
  if ($hwnd -eq [IntPtr]::Zero) { Write-Warning "no Irori window for $link"; continue }
  $r = New-Object IroriWin+RECT
  # DWMWA_EXTENDED_FRAME_BOUNDS: the visible window, without the invisible resize border.
  [void][IroriWin]::DwmGetWindowAttribute($hwnd, 9, [ref]$r, 16)
  $bmp = [System.Drawing.Bitmap]::new($r.Right - $r.Left, $r.Bottom - $r.Top)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.Left, $r.Top, 0, 0, $bmp.Size)
  $file = Join-Path $Out ('{0:D2}-{1}.png' -f $i, ($link -replace '[/\\:*?"<>|%]', '-'))
  $bmp.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
  # A tab this build doesn't have leaves the previous page on screen.
  $hash = (Get-FileHash $file).Hash
  if ($hash -eq $lastHash) { Remove-Item $file; Write-Host "skipped $link (same as the previous page)"; continue }
  $lastHash = $hash
  Write-Host "captured $file"
}

Open-Link 'library'
Write-Host "Done: $Out"
