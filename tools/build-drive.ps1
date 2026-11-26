<#
.SYNOPSIS
  Assembles a ready-to-use OfflineRetouch drive. Runs on a DEVELOPER machine with internet.
  The resulting drive needs no internet and installs nothing on the host PC.

.EXAMPLE
  # Everything for an 8 GB / 16 GB audience onto a USB SSD mounted as F:
  .\tools\build-drive.ps1 -Drive F:\ -Packs low,mid -AppExe .\src-tauri\target\release\offline-retouch.exe

.EXAMPLE
  # Engines only (no models) into a test folder
  .\tools\build-drive.ps1 -Drive E:\OfflineRetouch-Drive -Packs @() -SkipLicenses

.EXAMPLE
  # Only (re)install the app exe and the read-me on an existing drive
  .\tools\build-drive.ps1 -Drive E:\OfflineRetouch-Drive -Packs @() -SkipEngines -SkipLicenses -AppExe <path>\offline-retouch.exe

.EXAMPLE
  # Also put the WebView2 Fixed Version runtime (v158: 420 MB download, 945 MB on disk) in app\webview2,
  # for PCs without WebView2 (rare: some stripped-down or offline Windows 10 installs)
  .\tools\build-drive.ps1 -Drive F:\ -Packs low -WebView2

.EXAMPLE
  # Re-hash every model file already on a drive against Hugging Face's SHA-256 (downloads no model data)
  .\tools\build-drive.ps1 -Drive F:\ -Verify

.NOTES
  -Packs accepts low, mid, high, a comma list ("low,mid"), or @() / none for no models. The comma and
  @() forms also work through "powershell -File", where PowerShell passes them as plain strings.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string] $Drive,
  [string[]] $Packs = @('low'),
  [ValidateSet('cpu', 'vulkan', 'cuda')] [string[]] $Backends = @('cpu', 'vulkan'),
  [string] $AppExe,
  [switch] $SkipEngines,
  [switch] $SkipModels,
  [switch] $SkipLicenses,
  [switch] $SkipHashCheck,
  [switch] $KeepCache,
  # Download the WebView2 Fixed Version runtime (x64) into <drive>\app\webview2.
  [switch] $WebView2,
  # Use an already downloaded Microsoft.WebView2.FixedVersionRuntime.<ver>.x64.cab (implies -WebView2).
  [string] $WebView2Cab,
  # Only re-hash the model files on the drive and compare them with Hugging Face. Changes nothing.
  [switch] $Verify
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest is 10x slower with the progress bar
$ToolsDir = $PSScriptRoot
$Lock = Get-Content (Join-Path $ToolsDir 'engines.lock.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$Catalog = Get-Content (Join-Path $ToolsDir 'catalog.source.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$UA = @{ 'User-Agent' = 'offline-retouch-drive-builder' }

# Normalise -Packs. Through "powershell -File" PowerShell does not parse arrays, so "-Packs @()" arrives
# as the literal string '@()' and "-Packs low,mid" as the single string 'low,mid'.
$Packs = @($Packs | ForEach-Object { "$_" -split '[,;\s]+' } |
    ForEach-Object { $_.Trim().ToLower() } |
    Where-Object { $_ -and ($_ -notin '@()', '()', 'none', '""', "''") } |
    Select-Object -Unique)
foreach ($p in $Packs) {
  if (-not $Catalog.packs.$p) { throw "Unknown pack '$p'. Valid: $(($Catalog.packs.PSObject.Properties.Name | Where-Object { $_ -notlike '_*' }) -join ', ') (or @() for none)" }
}
if ($WebView2Cab) { $WebView2 = [switch]$true }
if ($AppExe -and -not (Test-Path $AppExe -PathType Leaf)) { throw "AppExe not found: $AppExe" }

$Drive = [IO.Path]::GetFullPath($Drive)
$Cache = Join-Path $Drive '_build_cache'
if (-not $Verify) {
  foreach ($d in 'app\engines', 'models\llm', 'models\image', 'data', 'licenses', '_build_cache') {
    New-Item -ItemType Directory -Force (Join-Path $Drive $d) | Out-Null
  }
}

function Write-Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }

function Test-DriveFileSystem {
  $root = [IO.Path]::GetPathRoot($Drive)
  $vol = Get-Volume -DriveLetter $root.Substring(0, 1) -ErrorAction SilentlyContinue
  if ($vol -and $vol.FileSystemType -eq 'FAT32') {
    throw "Drive $root is FAT32, which cannot hold files over 4 GB. Reformat it as exFAT or NTFS."
  }
}

function Get-Download([string]$Url, [string]$OutFile) {
  # curl.exe ships with Windows 10 1803+; supports resume (-C -) and retries.
  $dir = Split-Path $OutFile -Parent
  New-Item -ItemType Directory -Force $dir | Out-Null
  # curl prints progress on stderr; PowerShell 5.1 would turn that into terminating errors under 'Stop'.
  $prev = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
  try { & curl.exe -L --fail --retry 5 --retry-delay 3 -C - -A 'offline-retouch-drive-builder' -o $OutFile $Url 2>&1 | Out-Host }
  finally { $ErrorActionPreference = $prev }
  if ($LASTEXITCODE -ne 0) { throw "Download failed ($LASTEXITCODE): $Url" }
}

function Expand-Flat([string]$Zip, [string]$Dest) {
  # Extract and flatten a single top-level folder if the archive has one.
  $tmp = Join-Path $Cache ('x_' + [IO.Path]::GetFileNameWithoutExtension($Zip))
  if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
  Expand-Archive -Path $Zip -DestinationPath $tmp -Force
  $items = Get-ChildItem $tmp
  $src = if ($items.Count -eq 1 -and $items[0].PSIsContainer) { $items[0].FullName } else { $tmp }
  New-Item -ItemType Directory -Force $Dest | Out-Null
  Copy-Item -Path (Join-Path $src '*') -Destination $Dest -Recurse -Force
  Remove-Item -Recurse -Force $tmp
}

# ---------------------------------------------------------------- engines
function Install-Engines {
  foreach ($engine in @('sd')) {
    $spec = $Lock.$engine
    foreach ($backend in $Backends) {
      $asset = $spec.assets.$backend
      if (-not $asset) { Write-Warning "$engine has no '$backend' build pinned; skipping."; continue }
      $dest = Join-Path $Drive "app\engines\$engine\$backend"
      $marker = Join-Path $dest '.build-tag'
      if ((Test-Path $marker) -and ((Get-Content $marker -Raw).Trim() -eq "$($spec.tag)")) {
        Write-Host "  $engine/$backend already at $($spec.tag)"; continue
      }
      Write-Step "Engine $engine/$backend ($($spec.tag))"
      if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
      $zip = Join-Path $Cache $asset
      Get-Download "https://github.com/$($spec.repo)/releases/download/$($spec.tag)/$asset" $zip
      Expand-Flat $zip $dest
      if ($backend -eq 'cuda' -and $spec.assets.cuda_runtime) {
        $rt = Join-Path $Cache $spec.assets.cuda_runtime
        Get-Download "https://github.com/$($spec.repo)/releases/download/$($spec.tag)/$($spec.assets.cuda_runtime)" $rt
        Expand-Flat $rt $dest
      }
      Set-Content -Path $marker -Value $spec.tag -Encoding ascii
    }
  }
}

# ---------------------------------------------------------------- models
$HfTreeCache = @{}
function Get-HfFileInfo([string]$Repo, [string]$File) {
  $dir = Split-Path $File -Parent
  $key = "$Repo|$dir"
  if (-not $HfTreeCache.ContainsKey($key)) {
    $url = "https://huggingface.co/api/models/$Repo/tree/main"
    if ($dir) { $url += '/' + ($dir -replace '\\', '/') }
    $HfTreeCache[$key] = Invoke-RestMethod -Headers $UA $url
  }
  $entry = $HfTreeCache[$key] | Where-Object { $_.path -eq ($File -replace '\\', '/') } | Select-Object -First 1
  if (-not $entry) { throw "File not found on Hugging Face: $Repo/$File" }
  [pscustomobject]@{
    Size   = [int64]$(if ($entry.lfs) { $entry.lfs.size } else { $entry.size })
    Sha256 = $(if ($entry.lfs) { $entry.lfs.oid } else { $null })
  }
}

function Find-SdCli {
  foreach ($b in 'cpu', 'vulkan', 'cuda') {
    $p = Join-Path $Drive "app\engines\sd\$b\sd-cli.exe"
    if (Test-Path $p) { return $p }
  }
  throw 'sd-cli.exe not found; install engines first (needed to convert checkpoints).'
}

function Install-ModelFile($Model, [string]$Role, $FileSpec) {
  $target = Join-Path $Drive ("models\" + ($FileSpec.path -replace '/', '\'))
  $info = Get-HfFileInfo $FileSpec.repo $FileSpec.file

  if ($FileSpec.convert) {
    # Download the official checkpoint, convert to GGUF with the pinned sd-cli, keep only the result.
    if (Test-Path $target) { Write-Host "  $($Model.id)/$Role converted file present"; return }
    $src = Join-Path $Cache ($FileSpec.repo -replace '/', '__') | Join-Path -ChildPath (Split-Path $FileSpec.file -Leaf)
    if (-not ((Test-Path $src) -and (Get-Item $src).Length -eq $info.Size)) {
      Write-Step "Download $($FileSpec.repo)/$($FileSpec.file) ($([math]::Round($info.Size/1GB,2)) GB)"
      Get-Download "https://huggingface.co/$($FileSpec.repo)/resolve/main/$($FileSpec.file)?download=true" $src
    }
    if (-not $SkipHashCheck -and $info.Sha256) {
      $h = (Get-FileHash $src -Algorithm SHA256).Hash.ToLower()
      if ($h -ne $info.Sha256) { Remove-Item $src; throw "SHA-256 mismatch for $src" }
    }
    Write-Step "Convert $($Model.id) -> $($FileSpec.convert)"
    New-Item -ItemType Directory -Force (Split-Path $target -Parent) | Out-Null
    $prev = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    try { & (Find-SdCli) -M convert -m $src -o $target --type $FileSpec.convert 2>&1 | Out-Host }
    finally { $ErrorActionPreference = $prev }
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $target)) { throw "Conversion failed for $($Model.id)" }
    return
  }

  if ((Test-Path $target) -and (Get-Item $target).Length -eq $info.Size) {
    Write-Host "  $($Model.id)/$Role present ($([math]::Round($info.Size/1GB,2)) GB)"
  } else {
    Write-Step "Download $($Model.id)/$Role ($([math]::Round($info.Size/1GB,2)) GB)"
    Get-Download "https://huggingface.co/$($FileSpec.repo)/resolve/main/$($FileSpec.file)?download=true" $target
  }
  if (-not $SkipHashCheck -and $info.Sha256) {
    Write-Host "  verifying SHA-256..."
    $h = (Get-FileHash $target -Algorithm SHA256).Hash.ToLower()
    if ($h -ne $info.Sha256) { Remove-Item $target; throw "SHA-256 mismatch for $target (expected $($info.Sha256), got $h)" }
  }
}

function Install-Models {
  $ids = @()
  foreach ($p in $Packs) {
    $list = $Catalog.packs.$p
    if (-not $list) { throw "Unknown pack '$p'. Valid: $(($Catalog.packs.PSObject.Properties.Name) -join ', ')" }
    $ids += $list
  }
  $ids = $ids | Select-Object -Unique
  foreach ($m in $Catalog.models | Where-Object { $ids -contains $_.id }) {
    foreach ($prop in $m.files.PSObject.Properties) { Install-ModelFile $m $prop.Name $prop.Value }
  }
}

function Write-RuntimeCatalog {
  # The app reads this. It lists every catalog model; ones whose files are missing show as "not installed".
  $out = [ordered]@{ version = $Catalog.version; generated = (Get-Date).ToString('s'); models = @() }
  foreach ($m in $Catalog.models) {
    $files = [ordered]@{}
    foreach ($prop in $m.files.PSObject.Properties) { $files[$prop.Name] = $prop.Value.path }
    $entry = [ordered]@{}
    foreach ($k in 'id', 'name', 'kind', 'tier', 'description', 'license', 'license_url', 'capabilities', 'min_ram_gb', 'size_mb', 'untested', 'defaults') {
      if ($null -ne $m.$k) { $entry[$k] = $m.$k }
    }
    $entry['files'] = $files
    $out.models += $entry
  }
  $json = $out | ConvertTo-Json -Depth 10
  [IO.File]::WriteAllText((Join-Path $Drive 'models\catalog.json'), $json, (New-Object Text.UTF8Encoding $false))
  Write-Host "  wrote models\catalog.json ($($out.models.Count) models)"
}

# ---------------------------------------------------------------- licenses
function Install-Licenses {
  Write-Step 'Licenses'
  $lic = Join-Path $Drive 'licenses'
  New-Item -ItemType Directory -Force (Join-Path $lic 'models') | Out-Null
  $sources = @(
    @{ name = 'ggml-LICENSE.txt'; url = 'https://raw.githubusercontent.com/ggml-org/ggml/master/LICENSE' },
    @{ name = 'stable-diffusion.cpp-LICENSE.txt'; url = 'https://raw.githubusercontent.com/leejet/stable-diffusion.cpp/master/LICENSE' },
    @{ name = 'Apache-2.0.txt'; url = 'https://www.apache.org/licenses/LICENSE-2.0.txt' }
  )
  foreach ($s in $sources) {
    try { Invoke-WebRequest -UseBasicParsing -Headers $UA $s.url -OutFile (Join-Path $lic $s.name) }
    catch { Write-Warning "Could not fetch $($s.url): $($_.Exception.Message)" }
  }
  foreach ($m in $Catalog.models) {
    $repo = ($m.license_url -replace '^https://huggingface.co/', '')
    $saved = $false
    foreach ($name in 'LICENSE', 'LICENSE.md', 'LICENSE.txt') {
      try {
        Invoke-WebRequest -UseBasicParsing -Headers $UA "https://huggingface.co/$repo/resolve/main/$name" -OutFile (Join-Path $lic "models\$($m.id)-LICENSE.txt")
        $saved = $true; break
      } catch { }
    }
    if (-not $saved) {
      Set-Content -Path (Join-Path $lic "models\$($m.id)-LICENSE.txt") -Encoding utf8 -Value "License: $($m.license)`nSource: $($m.license_url)`n"
    }
  }
  if ($Catalog.models | Where-Object id -eq 'sd15-lcm') {
    try {
      Invoke-WebRequest -UseBasicParsing -Headers $UA 'https://huggingface.co/latent-consistency/lcm-lora-sdv1-5/resolve/main/README.md' -OutFile (Join-Path $lic 'models\sd15-lcm-lora-README.txt')
    } catch { }
  }
  Copy-Item (Join-Path $ToolsDir '..\docs\THIRD_PARTY_NOTICES.md') (Join-Path $lic 'THIRD_PARTY_NOTICES.md') -ErrorAction SilentlyContinue
}

# ---------------------------------------------------------------- WebView2 Fixed Version runtime
# Microsoft publishes no stable download URL for the Fixed Version runtime. The official download page
# embeds per-build links (https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/<guid>/
# Microsoft.WebView2.FixedVersionRuntime.<version>.x64.cab) for the latest two major versions only, so we
# read them from that page. If the page layout changes, download the .cab by hand and pass -WebView2Cab.
$WebView2Page = 'https://developer.microsoft.com/en-us/microsoft-edge/webview2/'
$WebView2Eula = 'https://developer.microsoft.com/microsoft-edge/api/eula/webview2'

function Get-WebView2CabLink {
  $html = (Invoke-WebRequest -UseBasicParsing -Headers @{ 'User-Agent' = 'Mozilla/5.0' } $WebView2Page).Content
  $html = $html -replace '\\u002F', '/'
  $re = 'https://msedge\.sf\.dl\.delivery\.mp\.microsoft\.com/filestreamingservice/files/[0-9A-Fa-f-]+/Microsoft\.WebView2\.FixedVersionRuntime\.(\d+\.\d+\.\d+\.\d+)\.x64\.cab'
  $links = [regex]::Matches($html, $re) | ForEach-Object {
    [pscustomobject]@{ Url = $_.Value; Version = [version]$_.Groups[1].Value }
  }
  if (-not $links) {
    throw "No Fixed Version x64 link found on $WebView2Page. Download the x64 .cab there by hand and pass -WebView2Cab <file>."
  }
  $links | Sort-Object Version -Descending | Select-Object -First 1
}

function Save-WebView2License {
  # The runtime is redistributed under Microsoft's license terms; ship them next to it.
  try {
    # The API sends UTF-8 without a charset, so decode the bytes ourselves (PowerShell 5.1 would assume Latin-1).
    $bytes = (Invoke-WebRequest -UseBasicParsing -Headers $UA $WebView2Eula).RawContentStream.ToArray()
    $eula = ([Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json).evergreenHtml
    # Source line breaks are formatting only: collapse them, then break at block-level tags.
    $text = $eula -replace '\s+', ' ' -replace '(?i)<\s*(br|/p|/div|/li|/h\d)[^>]*>', "`n" -replace '<[^>]+>', ' '
    $text = [Net.WebUtility]::HtmlDecode($text)
    $text = ($text -split "`n" | ForEach-Object { ($_ -replace '\s+', ' ').Trim() } | Where-Object { $_ }) -join "`r`n`r`n"
    New-Item -ItemType Directory -Force (Join-Path $Drive 'licenses') | Out-Null
    [IO.File]::WriteAllText((Join-Path $Drive 'licenses\Microsoft-Edge-WebView2-Runtime-LICENSE.txt'),
      "Source: $WebView2Eula`r`n`r`n$($text.Trim())`r`n", (New-Object Text.UTF8Encoding $true))
  } catch { Write-Warning "Could not fetch the WebView2 license from $WebView2Eula : $($_.Exception.Message)" }
}

function Install-WebView2 {
  Write-Step 'WebView2 Fixed Version runtime (x64)'
  $dest = Join-Path $Drive 'app\webview2'
  $marker = Join-Path $dest '.usbai-version'
  if ($WebView2Cab) {
    $cab = (Resolve-Path $WebView2Cab).Path
    $version = if ((Split-Path $cab -Leaf) -match 'FixedVersionRuntime\.(\d+\.\d+\.\d+\.\d+)\.') { $Matches[1] } else { 'unknown' }
  } else {
    $link = Get-WebView2CabLink
    $version = "$($link.Version)"
    if ((Test-Path $marker) -and ((Get-Content $marker -Raw).Trim() -eq $version) -and
        (Test-Path (Join-Path $dest 'msedgewebview2.exe'))) {
      Write-Host "  WebView2 $version already installed"; Save-WebView2License; return
    }
    $cab = Join-Path $Cache (Split-Path $link.Url -Leaf)
    Write-Host "  $($link.Url)"
    Get-Download $link.Url $cab
  }
  # The cab holds one folder, Microsoft.WebView2.FixedVersionRuntime.<ver>.x64\, with msedgewebview2.exe in it.
  # Microsoft recommends expand.exe (Explorer can produce a wrong folder layout). We flatten that folder into
  # app\webview2, because main.rs looks for app\webview2\msedgewebview2.exe.
  $x = Join-Path $Cache 'x_webview2'
  if (Test-Path $x) { Remove-Item -Recurse -Force $x }
  New-Item -ItemType Directory -Force $x | Out-Null
  # Full System32 paths: a Git-for-Windows PATH would otherwise pick its own (unrelated) expand.
  & (Join-Path $env:SystemRoot 'System32\expand.exe') $cab -F:* $x | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "expand.exe failed ($LASTEXITCODE) on $cab" }
  $exe = Get-ChildItem $x -Recurse -Filter 'msedgewebview2.exe' | Select-Object -First 1
  if (-not $exe) { throw "msedgewebview2.exe not found in $cab" }
  if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
  New-Item -ItemType Directory -Force $dest | Out-Null
  Copy-Item -Path (Join-Path $exe.DirectoryName '*') -Destination $dest -Recurse -Force
  Remove-Item -Recurse -Force $x
  Set-Content -Path $marker -Value $version -Encoding ascii
  # Windows 10 + Fixed Version 120 or later: the renderer runs in an AppContainer and needs read access
  # for ALL APPLICATION PACKAGES (S-1-15-2-1) and ALL RESTRICTED APPLICATION PACKAGES (S-1-15-2-2).
  # NTFS keeps these grants on the drive; exFAT has no permissions, so nothing is needed there.
  # (The app re-applies them at startup in case the folder was copied and lost them.)
  $prev = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
  try { & (Join-Path $env:SystemRoot 'System32\icacls.exe') $dest /grant '*S-1-15-2-2:(OI)(CI)(RX)' '*S-1-15-2-1:(OI)(CI)(RX)' /Q 2>&1 | Out-Null }
  finally { $ErrorActionPreference = $prev }
  if ($LASTEXITCODE -ne 0) { Write-Warning "icacls returned $LASTEXITCODE (expected on exFAT/FAT drives, which have no permissions)." }
  Save-WebView2License
  $mb = (Get-ChildItem $dest -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
  Write-Host ("  installed WebView2 {0} in app\webview2 ({1:N0} MB)" -f $version, $mb)
}

# ---------------------------------------------------------------- verify
function Test-ModelHashes {
  Write-Step "Verify model files on $Drive against Hugging Face SHA-256"
  $rows = @()
  foreach ($m in $Catalog.models) {
    foreach ($prop in $m.files.PSObject.Properties) {
      $f = $prop.Value
      $target = Join-Path $Drive ('models\' + ($f.path -replace '/', '\'))
      if (-not (Test-Path $target)) { continue }
      $label = "$($m.id)/$($prop.Name)"
      $len = (Get-Item $target).Length
      if ($f.convert) {
        $rows += [pscustomobject]@{ File = $label; Result = 'SKIPPED'; Detail = 'converted on the build machine; no upstream hash' }
        continue
      }
      try { $info = Get-HfFileInfo $f.repo $f.file }
      catch {
        $rows += [pscustomobject]@{ File = $label; Result = 'ERROR'; Detail = "Hugging Face lookup failed: $($_.Exception.Message)" }
        continue
      }
      if ($len -ne $info.Size) {
        $rows += [pscustomobject]@{ File = $label; Result = 'MISMATCH'; Detail = "size $len, expected $($info.Size)" }
      } elseif (-not $info.Sha256) {
        $rows += [pscustomobject]@{ File = $label; Result = 'SKIPPED'; Detail = 'no SHA-256 published (not an LFS file)' }
      } else {
        Write-Host ("  hashing {0} ({1:N2} GB)..." -f $label, ($len / 1GB))
        $h = (Get-FileHash $target -Algorithm SHA256).Hash.ToLower()
        if ($h -eq $info.Sha256) { $rows += [pscustomobject]@{ File = $label; Result = 'OK'; Detail = $h } }
        else { $rows += [pscustomobject]@{ File = $label; Result = 'MISMATCH'; Detail = "sha256 $h, expected $($info.Sha256)" } }
      }
    }
  }
  $rows | Format-Table -AutoSize -Wrap | Out-Host
  $bad = @($rows | Where-Object { $_.Result -in 'MISMATCH', 'ERROR' })
  if (-not $rows) { Write-Warning "No catalog model files found under $Drive\models." }
  if ($bad.Count) {
    Write-Host "$($bad.Count) problem(s). Re-run without -Verify (and with the same -Packs) to re-download bad files." -ForegroundColor Red
    exit 1
  }
  Write-Host "All $(@($rows | Where-Object Result -eq 'OK').Count) hashed file(s) match." -ForegroundColor Green
  exit 0
}

# ---------------------------------------------------------------- READ ME FIRST.txt
function ConvertTo-PlainText([string]$Markdown) {
  # Turns docs/USER_GUIDE.md into plain text that reads well in Notepad: no markup, tables become
  # indented lists, long lines wrap at 90 columns, Windows line endings.
  $out = New-Object Collections.Generic.List[string]
  $table = New-Object Collections.Generic.List[object]
  function Format-Inline([string]$s) {
    $s = $s -replace '\[([^\]]+)\]\(([^)]+)\)', '$1 ($2)'
    $s = $s -replace '\*\*([^*]+)\*\*', '$1' -replace '`([^`]+)`', '$1'
    $s = $s -replace [char]0x2013, '-' -replace [char]0x2014, '-' -replace [char]0x00D7, 'x' -replace [char]0x2192, '->'
    $s = $s -replace "[$([char]0x2018)$([char]0x2019)]", "'" -replace "[$([char]0x201C)$([char]0x201D)]", '"' -replace [char]0x2026, '...'
    $s
  }
  function Add-Wrapped([string]$text, [string]$indent, [string]$hang) {
    $line = $indent
    foreach ($w in ($text -split ' ' | Where-Object { $_ })) {
      if ($line.Trim() -and ($line.Length + 1 + $w.Length) -gt 90) { $out.Add($line.TrimEnd()); $line = $hang }
      $line = if ($line.Trim()) { "$line $w" } else { "$line$w" }
    }
    if ($line.Trim()) { $out.Add($line.TrimEnd()) }
  }
  function Flush-Table {
    if ($table.Count -lt 2) { $table.Clear(); return }
    $head = $table[0]
    foreach ($r in $table[1..($table.Count - 1)]) {
      Add-Wrapped ("* " + $r[0]) '  ' '    '
      if ($r.Count -eq 2) { Add-Wrapped $r[1] '      ' '      ' }
      else { for ($i = 1; $i -lt $r.Count; $i++) { Add-Wrapped ("$($head[$i]): $($r[$i])") '      ' '        ' } }
    }
    $out.Add('')
    $table.Clear()
  }
  # Join soft-wrapped continuation lines onto the line they continue (Markdown renders them as one).
  $logical = New-Object Collections.Generic.List[string]
  foreach ($l in ($Markdown -split "\r?\n")) {
    $prev = if ($logical.Count) { $logical[$logical.Count - 1] } else { '' }
    $isBlock = $l -match '^\s*([-*]|\d+\.)\s+|^\s*[#|>]|^\s*$'
    $prevOpen = $prev.Trim() -and ($prev -notmatch '^\s*[#|]')
    if (-not $isBlock -and $prevOpen) { $logical[$logical.Count - 1] = $prev.TrimEnd() + ' ' + $l.Trim() }
    else { $logical.Add($l) }
  }
  foreach ($raw in $logical) {
    if ($raw -match '^\s*\|') {
      if ($raw -match '^\s*\|[\s:|-]+\|\s*$') { continue }   # header separator row
      $cells = @(($raw.Trim().Trim('|') -split '\|') | ForEach-Object { Format-Inline $_.Trim() })
      $table.Add($cells)
      continue
    }
    if ($table.Count) { Flush-Table }
    $line = Format-Inline $raw
    if ($line -match '^(#+)\s+(.*)$') {
      $title = $Matches[2]
      if ($out.Count -and $out[$out.Count - 1] -ne '') { $out.Add('') }
      if ($Matches[1].Length -eq 1) { $out.Add($title.ToUpper()); $out.Add('=' * $title.Length) }
      else { $out.Add($title.ToUpper()); $out.Add('-' * $title.Length) }
      continue
    }
    if ($line -match '^(\s*)>\s?(.*)$') { $line = "$($Matches[1])$($Matches[2])" }
    if ($line -match '^(\s*)([-*]|\d+\.)\s+(.*)$') {
      $ind = '  ' + $Matches[1]; $marker = $Matches[2]; $body = $Matches[3]
      $bullet = if ($marker -match '\d') { $marker } else { '-' }
      Add-Wrapped "$bullet $body" $ind ($ind + (' ' * ($bullet.Length + 1)))
      continue
    }
    if (-not $line.Trim()) { if ($out.Count -and $out[$out.Count - 1] -ne '') { $out.Add('') }; continue }
    $lead = [regex]::Match($line, '^\s*').Value
    Add-Wrapped $line.Trim() $lead $lead
  }
  if ($table.Count) { Flush-Table }
  ($out -join "`r`n").TrimEnd() + "`r`n"
}

function Write-ReadMe {
  $md = Get-Content (Join-Path $ToolsDir '..\docs\USER_GUIDE.md') -Raw -Encoding UTF8
  $txt = ConvertTo-PlainText $md
  # UTF-8 with BOM so every Notepad version detects the encoding.
  [IO.File]::WriteAllText((Join-Path $Drive 'READ ME FIRST.txt'), $txt, (New-Object Text.UTF8Encoding $true))
  Remove-Item (Join-Path $Drive 'READ ME FIRST.md') -ErrorAction SilentlyContinue
  Write-Host '  wrote READ ME FIRST.txt'
}

# ---------------------------------------------------------------- main
if ($Verify) { Test-ModelHashes }   # exits
Test-DriveFileSystem
if (-not $SkipEngines) { Write-Step 'Engines'; Install-Engines }
if (-not $SkipModels -and $Packs.Count -gt 0) { Install-Models }
Write-RuntimeCatalog
if (-not $SkipLicenses) { Install-Licenses }
if ($WebView2) { Install-WebView2 }

if ($AppExe) {
  Write-Step 'App'
  $exeDest = Join-Path $Drive 'OfflineRetouch.exe'
  try { Copy-Item $AppExe $exeDest -Force }
  catch { throw "Could not copy the app to $exeDest. Close 'OfflineRetouch.exe' if it is running. ($($_.Exception.Message))" }
  $v = (Get-Item $exeDest).VersionInfo
  Write-Host ("  OfflineRetouch.exe {0} ({1:N1} MB)" -f $v.ProductVersion, ((Get-Item $exeDest).Length / 1MB))
}
Write-ReadMe

if (-not $KeepCache) { Remove-Item -Recurse -Force $Cache -ErrorAction SilentlyContinue }

$size = (Get-ChildItem $Drive -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
Write-Host ("`nDone. Drive content: {0:N1} GB at {1}" -f ($size / 1GB), $Drive) -ForegroundColor Green
