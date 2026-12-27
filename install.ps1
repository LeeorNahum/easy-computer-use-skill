# Installs Easy Computer Use for the current Windows user, without admin rights:
#   irm https://raw.githubusercontent.com/LeeorNahum/easy-computer-use-skill/main/install.ps1 | iex
# It downloads the latest release's program, checks it against the release's checksums and has it install itself.
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue' # the progress bar makes the download many times slower
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $release = if ($env:ECU_RELEASE_SOURCE) { $env:ECU_RELEASE_SOURCE } else { 'https://github.com/LeeorNahum/easy-computer-use-skill/releases/latest/download' }
  # The computer's own architecture, also from a 32-bit or an emulated PowerShell
  $cpu = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
  $asset = if ($cpu -eq 'ARM64') { 'easy-computer-use-windows-arm64.exe' } elseif ($cpu -eq 'AMD64') { 'easy-computer-use-windows-x64.exe' } else { throw "Easy Computer Use has no program for this processor ($cpu)." }
  $folder = Join-Path ([IO.Path]::GetTempPath()) ('easy-computer-use-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
  New-Item -ItemType Directory $folder | Out-Null
  try {
    $program = Join-Path $folder 'easy-computer-use.exe'
    $sums = Join-Path $folder 'SHA256SUMS'
    Invoke-WebRequest "$release/SHA256SUMS" -OutFile $sums -UseBasicParsing
    Invoke-WebRequest "$release/$asset" -OutFile $program -UseBasicParsing
    $expected = (Get-Content $sums | Where-Object { $_ -match "^([0-9a-f]{64})\s+\*?$([regex]::Escape($asset))$" } | ForEach-Object { $Matches[1] })
    if (-not $expected) { throw "The release lists no checksum for $asset." }
    # .NET's own, since Get-FileHash is missing where another PowerShell's modules shadow this one's
    $stream = [IO.File]::OpenRead($program)
    try { $actual = -join ([Security.Cryptography.SHA256]::Create().ComputeHash($stream) | ForEach-Object { $_.ToString('x2') }) } finally { $stream.Dispose() }
    if ($actual -ne $expected) { throw 'The download does not match its checksum, so nothing was installed. Run this again.' }
    & $program install
  } finally { Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue }
}
