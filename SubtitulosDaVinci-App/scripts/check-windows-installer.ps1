# Installs SubtitulosDaVinci without questions, checks its libraries, transcribes without
# internet, opens the window and uninstalls it. It needs an administrator, because it
# blocks the app's internet access in the firewall.
#
#   check-windows-installer.ps1 <installer> <folder with models> <output folder>
#
# For a computer to test on: it removes the SubtitulosDaVinci that is installed.

param(
  [Parameter(Mandatory)][string]$Installer,
  [Parameter(Mandatory)][string]$Models,
  [Parameter(Mandatory)][string]$Out
)

$ErrorActionPreference = 'Stop'
$speech = Join-Path $PSScriptRoot '..\src-tauri\tests\speech' | Resolve-Path
$Installer = Resolve-Path $Installer
$Models = Resolve-Path $Models
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = Resolve-Path $Out

function Invoke-Checked([string]$Program, [string[]]$Arguments) {
  $log = New-TemporaryFile
  $errors = New-TemporaryFile
  # The app is a window program: PowerShell only waits for it this way. Not with -Wait,
  # which would also wait for the part of the app that stays to open it from Resolve.
  # The uninstaller takes its folder without quotes, whatever it is called.
  $quoted = $Arguments | ForEach-Object { if ($_ -match '\s' -and $_ -notlike '_`?=*') { "`"$_`"" } else { $_ } }
  $process = Start-Process $Program $quoted -PassThru -NoNewWindow `
    -RedirectStandardOutput $log -RedirectStandardError $errors
  # Without asking for it now, the exit code would be empty.
  $null = $process.Handle
  $ended = $process.WaitForExit(300000)
  Get-Content $log, $errors | Write-Host
  if (-not $ended) {
    Stop-Process $process
    throw "$Program $Arguments did not end within five minutes"
  }
  if ($process.ExitCode -ne 0) { throw "$Program $Arguments ended with $($process.ExitCode)" }
}

function Assert-Exists([string]$Path, [bool]$Expected = $true) {
  if ((Test-Path $Path) -ne $Expected) {
    throw $(if ($Expected) { "$Path is missing" } else { "$Path is still there" })
  }
}

Write-Host "== Installing $(Split-Path -Leaf $Installer)"
# Whether it has VNNI decides how ONNX Runtime multiplies, and once the text.
Write-Host "on $((Get-CimInstance Win32_Processor).Name)"
Invoke-Checked $Installer @('/S')
$entry = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', `
  'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
  Where-Object DisplayName -eq 'SubtitulosDaVinci'
$folder = $entry.InstallLocation.Trim('"')
$program = Join-Path $folder 'subtitulos-davinci.exe'
$script = Join-Path $env:APPDATA 'Blackmagic Design\DaVinci Resolve\Support\Fusion\Scripts\Utility\SubtitulosDaVinci.lua'
Assert-Exists $program
Assert-Exists $script
Write-Host "in $folder"
Get-ChildItem $folder | Format-Table Name, Length | Out-String | Write-Host

Write-Host '== Libraries'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$dumpbin = & $vswhere -latest -products * -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -Last 1
$delayed = $false
foreach ($line in & $dumpbin /dependents $program) {
  if ($line -match 'delay load') { $delayed = $true }
  if ($line -notmatch '^\s+(\S+\.dll)$') { continue }
  $library = $Matches[1]
  $where = if (Test-Path (Join-Path $folder $library)) { 'installed with the app' }
    elseif ($delayed) { 'optional' }
    # Files that come with every Windows 10 and 11, not the ones this computer happens to have.
    elseif ($library -match '^(vulkan-1|DirectML|vc|msvc|onnxruntime|concrt|openblas)') { $null }
    elseif ($library -match '^api-ms-win-' -or (Test-Path "$env:SystemRoot\System32\$library")) { 'part of Windows' }
  if (-not $where) { throw "$library is not installed with the app" }
  Write-Host "$library  $where"
}

Write-Host '== Transcribing without internet'
New-NetFirewallRule -DisplayName 'SubtitulosDaVinci check' -Direction Outbound -Program $program -Action Block | Out-Null
try {
  Invoke-Checked $program @('--version')
  Invoke-Checked $program @('--import-models', $Models)
  foreach ($clip in 'es', 'en', 'ja') {
    Invoke-Checked $program @("$speech\$clip.flac", '--format', 'json', '--output', "$Out\$clip.json")
  }
  Invoke-Checked $program @("$speech\es.flac", '--output', "$Out\es.srt")
  node "$PSScriptRoot\check-transcripts.mjs" $Out
  if ($LASTEXITCODE -ne 0) { throw 'The transcripts are wrong' }

  Write-Host '== The window'
  $window = Start-Process $program -PassThru
  $deadline = (Get-Date).AddSeconds(60)
  do {
    Start-Sleep -Seconds 1
    $window.Refresh()
    if ($window.HasExited) { throw "The app closed itself with $($window.ExitCode)" }
  } until ($window.MainWindowHandle -ne 0 -or (Get-Date) -gt $deadline)
  if ($window.MainWindowHandle -eq 0) { throw 'No window after a minute' }
  Start-Sleep -Seconds 10
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
  $picture.Save("$Out\window.png")
  $window.Refresh()
  if ($window.HasExited) { throw "The app closed itself with $($window.ExitCode)" }
  Stop-Process $window
  $window.WaitForExit()
} finally {
  Remove-NetFirewallRule -DisplayName 'SubtitulosDaVinci check'
}

Write-Host '== Uninstalling'
# The uninstaller starts a copy of itself and ends at once, unless it is told its folder.
Invoke-Checked (Join-Path $folder 'uninstall.exe') @('/S', "_?=$folder")
Assert-Exists $program $false
Assert-Exists $script $false
Write-Host "== $(Split-Path -Leaf $Installer) works"
