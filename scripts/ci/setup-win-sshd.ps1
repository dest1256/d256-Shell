# GitHub Actions, Windows runner: a TEST OpenSSH server on the runner itself (127.0.0.1) with a throw-away user, for the Windows
# tests of d256 Shell. Nothing else is contacted. The password is random, masked in the log and handed to the next steps only
# through the job environment (GITHUB_ENV); the private key stays in the runner's temp folder.
# Runs in Windows PowerShell 5.1 (it has the local accounts module natively). Every step is checked (a failing native command
# stops the script), and at the end a REAL ssh.exe logs in with the key (BatchMode): if that does not work the script prints
# what is needed to see why (sshd log, permissions) and fails, so that the tests, which would only report a confusing
# authentication error, are not run.
$ErrorActionPreference = 'Stop'

function Invoke-Native {
  # runs a native command, shows its output, and stops on a non-zero exit code
  param([Parameter(Mandatory)][string]$Exe, [string[]]$Arguments = @())
  $prev = $ErrorActionPreference; $ErrorActionPreference = 'Continue' # stderr of a native command is not an error by itself
  try { $out = & $Exe @Arguments 2>&1 | ForEach-Object { "$_" }; $code = $LASTEXITCODE } finally { $ErrorActionPreference = $prev }
  if ($out) { $out | ForEach-Object { Write-Host "  $_" } }
  if ($code -ne 0) { throw "$Exe $($Arguments -join ' ') failed with exit code $code" }
}

function Add-GithubEnv([string]$line) {
  # GITHUB_ENV: UTF-8 without a byte order mark (Out-File -Encoding utf8 of Windows PowerShell 5.1 would write one)
  [System.IO.File]::AppendAllText($env:GITHUB_ENV, "$line`n", (New-Object System.Text.UTF8Encoding $false))
}

function Show-State {
  # What decides a key login, printed in the open (no ::group::, so that it is in front of the eyes): the authorized keys file
  # byte by byte, the fingerprints, the sshd configuration that really applies to the user, the permissions, the sshd log.
  param([string]$Title)
  Write-Host "=============== $Title ==============="
  try {
    Write-Host '--- sshd service'; Get-Service sshd | Format-List Name, Status, StartType | Out-String | Write-Host
    $ak = 'C:\ProgramData\ssh\d256_authorized_keys'
    if (Test-Path $ak) {
      $b = [System.IO.File]::ReadAllBytes($ak)
      $hex = ($b | Select-Object -First 24 | ForEach-Object { $_.ToString('x2') }) -join ' '
      $lines = ([System.Text.Encoding]::ASCII.GetString($b) -split "`n").Where({ $_ -ne '' }).Count
      Write-Host "--- $ak : $($b.Length) bytes, $lines line(s), starts with: $hex ; CR bytes: $(($b | Where-Object { $_ -eq 13 }).Count) ; BOM: $($b.Length -ge 3 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB)"
      Write-Host (([System.Text.Encoding]::ASCII.GetString($b) -replace '\r', '<CR>' -replace '\n', '<LF>'))
      Write-Host '--- fingerprint of the file (ssh-keygen -lf):'; & ssh-keygen -lf $ak 2>&1 | ForEach-Object { Write-Host "  $_" }
    } else { Write-Host "--- $ak does not exist" }
    if ($script:KeyFile -and (Test-Path $script:KeyFile)) {
      Write-Host '--- fingerprint of the private key (ssh-keygen -lf):'; & ssh-keygen -lf $script:KeyFile 2>&1 | ForEach-Object { Write-Host "  $_" }
    }
    Write-Host '--- sshd -T for the user (what really applies):'
    & "$env:SystemRoot\System32\OpenSSH\sshd.exe" -T -C 'user=d256test,host=localhost,addr=127.0.0.1' 2>&1 |
      Where-Object { $_ -match '^(authorizedkeysfile|allowusers|passwordauthentication|pubkeyauthentication|strictmodes|authenticationmethods|loglevel|syslogfacility|authorizedprincipals|denyusers|allowgroups)' } |
      ForEach-Object { Write-Host "  $_" }
    Write-Host '--- sshd_config (no secrets in it)'; Get-Content 'C:\ProgramData\ssh\sshd_config' | Write-Host
    foreach ($f in @($ak, 'C:\ProgramData\ssh', $script:KeyFile)) {
      if ($f -and (Test-Path $f)) { Write-Host "--- permissions of $f"; icacls $f | Write-Host }
    }
    Write-Host '--- the user'; Get-LocalUser d256test | Format-List Name, Enabled, SID, PasswordRequired, LastLogon | Out-String | Write-Host
    $log = 'C:\ProgramData\ssh\logs\sshd.log'
    if (Test-Path $log) { Write-Host '--- sshd.log (tail)'; Get-Content $log -Tail 120 | Write-Host } else { Write-Host '--- no sshd.log file' }
    Write-Host '--- Event log OpenSSH/Operational (last 60)'
    Get-WinEvent -LogName 'OpenSSH/Operational' -MaxEvents 60 -ErrorAction SilentlyContinue |
      Sort-Object TimeCreated | ForEach-Object { "$($_.TimeCreated.ToString('HH:mm:ss')) $($_.Message -replace '\s+', ' ')" } | Write-Host
    Write-Host '--- listening on 22'; Get-NetTCPConnection -LocalPort 22 -ErrorAction SilentlyContinue | Format-Table -AutoSize | Out-String | Write-Host
  } catch { Write-Host "(diagnostics failed: $_)" }
  Write-Host "=============== end of $Title ==============="
}

function Pick([string]$set, [int]$n) { -join (1..$n | ForEach-Object { $set[(Get-Random -Maximum $set.Length)] }) }

$script:KeyFile = $null
try {
  # ---- the OpenSSH Server
  if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
    Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0 | Out-Null
  }
  if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) { throw 'the OpenSSH Server is not installed and could not be added' }
  Invoke-Native ssh @('-V')

  # ---- the user: New-LocalUser with a SecureString (`net user` asks Y/N for a password longer than 14 characters).
  # The password has characters of four classes, so that the complexity policy of the runner accepts it.
  $chars = (Pick 'ABCDEFGHJKLMNPQRSTUVWXYZ' 6) + (Pick 'abcdefghijkmnopqrstuvwxyz' 8) + (Pick '23456789' 6) + (Pick '-_.=+' 3)
  $pw = -join ($chars.ToCharArray() | Sort-Object { Get-Random })
  Write-Host "::add-mask::$pw"
  $sec = ConvertTo-SecureString $pw -AsPlainText -Force
  New-LocalUser -Name d256test -Password $sec -PasswordNeverExpires -UserMayNotChangePassword -AccountNeverExpires -Description 'd256 Shell test user (throw-away)' | Out-Null
  $u = Get-LocalUser -Name d256test
  if (-not $u -or -not $u.Enabled) { throw 'the user d256test was not created or is disabled' }
  Add-LocalGroupMember -Group (Get-LocalGroup -SID 'S-1-5-32-545') -Member d256test # Users
  Write-Host "user: $($u.Name) enabled=$($u.Enabled) sid=$($u.SID)"

  # ---- the key: no passphrase. `cmd` hands an empty argument to ssh-keygen the same way in every PowerShell version
  # (in pwsh 7.3+ '""' would be the passphrase of two quote characters).
  $key = Join-Path $env:RUNNER_TEMP 'd256test_key'
  $script:KeyFile = $key
  Remove-Item $key, "$key.pub" -ErrorAction SilentlyContinue
  Invoke-Native cmd @('/c', "ssh-keygen -q -t ed25519 -C d256test -N `"`" -f `"$key`"")
  Invoke-Native cmd @('/c', "ssh-keygen -y -P `"`" -f `"$key`" > NUL") # fails if the key has a passphrase
  # OpenSSH wants the private key readable by the current user only
  Invoke-Native icacls @($key, '/inheritance:r', '/grant:r', "$($env:USERNAME):(R)")

  # ---- authorized_keys: the profile of the user does not exist before the first login, so the key file is in a common folder
  # (sshd_config: AuthorizedKeysFile, a global line BEFORE the `Match Group administrators` block of the default file).
  $cfgDir = 'C:\ProgramData\ssh'
  $cfg = Join-Path $cfgDir 'sshd_config'
  if (-not (Test-Path $cfg)) { Start-Service sshd; Stop-Service sshd } # the first start writes the default sshd_config
  if (-not (Test-Path $cfg)) { throw "no $cfg" }
  $ak = Join-Path $cfgDir 'd256_authorized_keys'
  # one line, ASCII, LF, no BOM (ssh-keygen of Windows writes the .pub file with CR LF)
  $pub = (Get-Content "$key.pub" -Raw).Trim()
  if ($pub -notmatch '^ssh-ed25519 [A-Za-z0-9+/=]+( .*)?$') { throw "unexpected public key text: $pub" }
  [System.IO.File]::WriteAllText($ak, "$pub`n", (New-Object System.Text.ASCIIEncoding))
  # access: SYSTEM and Administrators (full), the user (read); nobody else (SIDs: the names depend on the language)
  Invoke-Native icacls @($ak, '/inheritance:r', '/grant', '*S-1-5-18:(F)', '*S-1-5-32-544:(F)', 'd256test:(R)')
  $mine = @"
# d256 Shell test server (GitHub Actions runner, throw-away): first values win, so these lines come first
AuthorizedKeysFile C:/ProgramData/ssh/d256_authorized_keys
PasswordAuthentication yes
PubkeyAuthentication yes
StrictModes no
AllowUsers d256test
SyslogFacility LOCAL0
LogLevel DEBUG3

"@
  $old = Get-Content $cfg -Raw
  if ($old -notmatch 'd256 Shell test server') { Set-Content -Path $cfg -Value ($mine + $old) -Encoding ascii }
  New-Item -ItemType Directory -Force "$cfgDir\logs" | Out-Null
  Invoke-Native "$env:SystemRoot\System32\OpenSSH\sshd.exe" @('-t') # checks the configuration

  # ---- /proc copies for the monitor (the remote is Windows: the SFTP of its sshd finds C:\proc as /proc)
  $src = Join-Path $PSScriptRoot 'proc'
  New-Item -ItemType Directory -Force 'C:\proc\net' | Out-Null
  Copy-Item "$src\*" 'C:\proc' -Recurse -Force
  Invoke-Native icacls @('C:\proc', '/grant', 'd256test:(OI)(CI)R', '/T', '/Q')

  Set-Service sshd -StartupType Manual
  Restart-Service sshd
  if ((Get-Service sshd).Status -ne 'Running') { throw 'sshd is not running' }
  $ok = $false
  foreach ($i in 1..30) {
    try { $c = New-Object System.Net.Sockets.TcpClient; $c.Connect('127.0.0.1', 22); $c.Close(); $ok = $true; break } catch { Start-Sleep -Milliseconds 500 }
  }
  if (-not $ok) { throw 'sshd does not listen on 127.0.0.1:22' }

  # the public key of the file must be the key of the private file
  $fpKey = (& ssh-keygen -lf $key 2>&1 | Out-String).Split(' ')[1]
  $fpAk = (& ssh-keygen -lf $ak 2>&1 | Out-String).Split(' ')[1]
  Write-Host "fingerprint of the private key: $fpKey ; of the authorized keys file: $fpAk"
  if (-not $fpKey -or $fpKey -ne $fpAk) { throw 'the authorized keys file does not hold the public key of the private key' }
  Show-State 'state before the control login'

  # ---- the control login: a real ssh.exe, with the key, no questions (BatchMode). The tests run only if this works.
  $kh = Join-Path $env:RUNNER_TEMP 'd256-control-known-hosts'
  Remove-Item $kh -ErrorAction SilentlyContinue
  $prev = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
  try {
    $out = & "$env:SystemRoot\System32\OpenSSH\ssh.exe" -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=no `
      -o "UserKnownHostsFile=$kh" -o IdentitiesOnly=yes -i $key d256test@127.0.0.1 'cmd /c echo d256-control-ok' 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
  } finally { $ErrorActionPreference = $prev }
  Write-Host ($out -join "`n")
  if ($code -ne 0 -or ($out -join "`n") -notmatch 'd256-control-ok') {
    Write-Host '=============== ssh -vvv of the control login ==============='
    $prev = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    try {
      & "$env:SystemRoot\System32\OpenSSH\ssh.exe" -vvv -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=no `
        -o "UserKnownHostsFile=$kh" -o IdentitiesOnly=yes -i $key d256test@127.0.0.1 'cmd /c echo d256-control-ok' 2>&1 | ForEach-Object { Write-Host "  $_" }
    } finally { $ErrorActionPreference = $prev }
    throw "the control login with the key failed (exit code $code)"
  }
  Write-Host 'control login with the key: ok'

  Add-GithubEnv 'D256_WIN_SSH_USER=d256test'
  Add-GithubEnv "D256_WIN_SSH_PASS=$pw"
  Add-GithubEnv "D256_WIN_SSH_KEY=$key"
} catch {
  Write-Host "::error::test sshd setup failed: $_"
  Show-State 'state after the failure'
  exit 1
}
