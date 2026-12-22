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

$SshDir = 'C:\ProgramData\ssh'
$SshdLog = "$SshDir\logs\sshd.log"
$AuthorizedKeys = "$SshDir\d256_authorized_keys"
$OpenSsh = "$env:SystemRoot\System32\OpenSSH"

function Get-SshdLog {
  # all lines of the file log of sshd (the service holds it open: read it with a shared handle)
  if (-not (Test-Path $SshdLog)) { return @() }
  $fs = [System.IO.File]::Open($SshdLog, 'Open', 'Read', 'ReadWrite')
  try { $r = New-Object System.IO.StreamReader $fs; return @($r.ReadToEnd() -split "`r?`n" | Where-Object { $_ }) } finally { $fs.Dispose() }
}

function Save-SshdLog {
  # into the artifacts of the job (no password is ever in it; the workflow checks all logs for the test password anyway)
  if ($env:GITHUB_WORKSPACE -and (Test-Path $SshdLog)) {
    New-Item -ItemType Directory -Force "$env:GITHUB_WORKSPACE\ci-logs" | Out-Null
    [System.IO.File]::WriteAllLines("$env:GITHUB_WORKSPACE\ci-logs\sshd.log", [string[]](Get-SshdLog))
  }
}

function Show-Section([string]$Title, [scriptblock]$Body) {
  # one part of the diagnostics: its failure does not stop the others. 'Continue': in Windows PowerShell 5.1 a line on the
  # stderr of a native command (2>&1) is a terminating error under 'Stop'.
  Write-Host "--- $Title"
  $ErrorActionPreference = 'Continue'
  try { & $Body 2>&1 | Out-String -Width 400 -Stream | Where-Object { $_.Trim() } | ForEach-Object { Write-Host "  $_" } }
  catch { Write-Host "  (this part failed: $_)" }
}

function Invoke-AsSystem([string]$CommandLine) {
  # `sshd -T -C user=...` needs the rights of the service account to look the user up (as an administrator it answers
  # "ga_init, unable to resolve user"): run it once as SYSTEM through the task scheduler
  $out = Join-Path $env:RUNNER_TEMP 'd256-as-system.txt'
  Remove-Item $out -ErrorAction SilentlyContinue
  $action = New-ScheduledTaskAction -Execute 'cmd.exe' -Argument "/c $CommandLine > `"$out`" 2>&1"
  $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
  Register-ScheduledTask -TaskName 'd256-as-system' -Action $action -Principal $principal -Force -ErrorAction Stop | Out-Null
  try {
    Start-ScheduledTask -TaskName 'd256-as-system' -ErrorAction Stop
    foreach ($i in 1..60) {
      Start-Sleep -Milliseconds 500
      $info = Get-ScheduledTaskInfo -TaskName 'd256-as-system'
      # 267011: not run yet, 267009: running
      if ((Test-Path $out) -and $info.LastTaskResult -ne 267009 -and $info.LastTaskResult -ne 267011) { break }
    }
    Get-Content $out -ErrorAction Stop
  } finally { Unregister-ScheduledTask -TaskName 'd256-as-system' -Confirm:$false }
}

function Show-State {
  # What decides a login, printed in the open (no ::group::): first the sshd log of the last connection.
  param([string]$Title)
  Write-Host "=============== $Title ==============="
  Show-Section 'sshd.log (DEBUG3), the last connection' {
    $lines = @(Get-SshdLog)
    if (-not $lines.Count) { return "no lines in $SshdLog" }
    $from = 0
    for ($i = $lines.Count - 1; $i -ge 0; $i--) { if ($lines[$i] -match 'Connection from ') { $from = $i; break } }
    $lines[$from..($lines.Count - 1)] | Select-Object -Last 250
  }
  Show-Section 'sshd -T for the user d256test, run as SYSTEM (what really applies)' {
    Invoke-AsSystem "$OpenSsh\sshd.exe -T -C user=d256test,host=localhost,addr=127.0.0.1" |
      Where-Object { $_ -match '^(authorizedkeysfile|passwordauthentication|pubkeyauthentication|strictmodes|authenticationmethods|loglevel|syslogfacility|subsystem|port )|ga_init|unable|error' }
  }
  Show-Section "authorized keys file $AuthorizedKeys" {
    $b = [System.IO.File]::ReadAllBytes($AuthorizedKeys)
    "bytes: $($b.Length); CR: $(($b | Where-Object { $_ -eq 13 } | Measure-Object).Count); BOM: $($b.Length -ge 3 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB)"
    [System.Text.Encoding]::ASCII.GetString($b) -replace '\r', '<CR>' -replace '\n', '<LF>'
    "owner: $((Get-Acl $AuthorizedKeys).Owner)"
  }
  Show-Section 'fingerprint of the file' { ssh-keygen -lf $AuthorizedKeys }
  Show-Section 'fingerprint of the private key' { ssh-keygen -lf $script:KeyFile }
  Show-Section 'sshd_config (no secrets in it)' { Get-Content "$SshDir\sshd_config" }
  foreach ($f in @($AuthorizedKeys, $SshDir, "$SshDir\logs", $script:KeyFile)) {
    Show-Section "permissions of $f" { icacls $f }
  }
  Show-Section 'the user' { Get-LocalUser d256test | Format-List Name, Enabled, SID, PasswordRequired, LastLogon }
  Show-Section 'sshd service' { Get-Service sshd | Format-List Name, Status, StartType }
  Show-Section 'Event log OpenSSH/Operational (last 40)' {
    Get-WinEvent -LogName 'OpenSSH/Operational' -MaxEvents 40 -ErrorAction Stop |
      Sort-Object TimeCreated | ForEach-Object { "$($_.TimeCreated.ToString('HH:mm:ss')) $($_.Message -replace '\s+', ' ')" }
  }
  Show-Section 'listening on 22' { Get-NetTCPConnection -LocalPort 22 -ErrorAction Stop | Format-Table -AutoSize }
  Write-Host "=============== end of $Title ==============="
}

function Test-ControlLogin([string]$Name, [string[]]$AuthArgs) {
  # a real ssh.exe, without questions; returns $true if the command ran. A failure prints the sshd log of this connection
  # and repeats the login with -vvv.
  $kh = Join-Path $env:RUNNER_TEMP 'd256-control-known-hosts'
  $base = @('-o', 'ConnectTimeout=15', '-o', 'StrictHostKeyChecking=no', '-o', "UserKnownHostsFile=$kh") + $AuthArgs +
    @('d256test@127.0.0.1', 'cmd /c echo d256-control-ok')
  $ErrorActionPreference = 'Continue'
  $before = @(Get-SshdLog).Count
  $out = $null | & "$OpenSsh\ssh.exe" @base 2>&1 | ForEach-Object { "$_" }
  $code = $LASTEXITCODE
  $ok = $code -eq 0 -and ($out -join "`n") -match 'd256-control-ok'
  Write-Host "=============== control login with the ${Name}: $(if ($ok) { 'OK' } else { "FAILED (exit code $code)" }) ==============="
  $out | ForEach-Object { Write-Host "  $_" }
  if (-not $ok) {
    Start-Sleep -Seconds 2 # let the service write the end of the connection
    Show-Section "sshd.log of the $Name login" { Get-SshdLog | Select-Object -Skip $before | Select-Object -Last 250 }
    Show-Section "ssh -vvv of the $Name login" { $null | & "$OpenSsh\ssh.exe" -vvv @base }
  }
  return $ok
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

  # ---- our own minimal sshd_config (no `Match Group administrators` block of the default file) and the authorized keys:
  # the profile of the user does not exist before the first login, so the key file is in a common folder.
  $cfg = "$SshDir\sshd_config"
  if (-not (Test-Path $cfg) -or -not (Test-Path "$SshDir\ssh_host_ed25519_key")) { Start-Service sshd; Stop-Service sshd } # the first start writes the host keys
  if (-not (Test-Path "$SshDir\ssh_host_ed25519_key")) { throw "no host key in $SshDir" }
  Stop-Service sshd -ErrorAction SilentlyContinue
  # one line, ASCII, LF, no BOM (ssh-keygen of Windows writes the .pub file with CR LF)
  $pub = (Get-Content "$key.pub" -Raw).Trim()
  if ($pub -notmatch '^ssh-ed25519 [A-Za-z0-9+/=]+( .*)?$') { throw "unexpected public key text: $pub" }
  [System.IO.File]::WriteAllText($AuthorizedKeys, "$pub`n", (New-Object System.Text.ASCIIEncoding))
  # owner Administrators; access: SYSTEM and Administrators only (SIDs: the names depend on the language)
  Invoke-Native icacls @($AuthorizedKeys, '/setowner', '*S-1-5-32-544')
  Invoke-Native icacls @($AuthorizedKeys, '/inheritance:r', '/grant:r', '*S-1-5-18:(F)', '*S-1-5-32-544:(F)')
  $text = @"
# d256 Shell test server (GitHub Actions runner, throw-away)
Port 22
AuthorizedKeysFile C:/ProgramData/ssh/d256_authorized_keys
PubkeyAuthentication yes
PasswordAuthentication yes
Subsystem sftp sftp-server.exe
SyslogFacility LOCAL0
LogLevel DEBUG3

"@
  Set-Content -Path $cfg -Value $text -Encoding ascii
  New-Item -ItemType Directory -Force "$SshDir\logs" | Out-Null
  Invoke-Native "$OpenSsh\sshd.exe" @('-t') # checks the configuration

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
  $fpAk = (& ssh-keygen -lf $AuthorizedKeys 2>&1 | Out-String).Split(' ')[1]
  Write-Host "fingerprint of the private key: $fpKey ; of the authorized keys file: $fpAk"
  if (-not $fpKey -or $fpKey -ne $fpAk) { throw 'the authorized keys file does not hold the public key of the private key' }

  # ---- the control logins: a real ssh.exe with the key, then with the password (which of the two fails says whether the
  # key or the user itself is the problem). The tests run only if both work.
  $keyOk = Test-ControlLogin 'key' @('-o', 'BatchMode=yes', '-o', 'IdentitiesOnly=yes', '-i', $key)
  # the password reaches ssh through SSH_ASKPASS: a small program that prints an environment variable (no file holds it)
  $askpass = Join-Path $env:RUNNER_TEMP 'd256-control-askpass.exe'
  Remove-Item $askpass -ErrorAction SilentlyContinue
  Add-Type -OutputType ConsoleApplication -OutputAssembly $askpass -TypeDefinition @'
public static class P { public static void Main() { System.Console.Out.Write(System.Environment.GetEnvironmentVariable("D256_CONTROL_PW") + "\n"); } }
'@
  $env:D256_CONTROL_PW = $pw
  $env:SSH_ASKPASS = $askpass
  $env:SSH_ASKPASS_REQUIRE = 'force'
  try {
    $pwOk = Test-ControlLogin 'password' @('-o', 'PubkeyAuthentication=no', '-o', 'PreferredAuthentications=password', '-o', 'NumberOfPasswordPrompts=1')
  } finally { Remove-Item Env:D256_CONTROL_PW, Env:SSH_ASKPASS, Env:SSH_ASKPASS_REQUIRE -ErrorAction SilentlyContinue }
  if (-not ($keyOk -and $pwOk)) { throw "control logins: key ok=$keyOk, password ok=$pwOk" }
  Save-SshdLog

  Add-GithubEnv 'D256_WIN_SSH_USER=d256test'
  Add-GithubEnv "D256_WIN_SSH_PASS=$pw"
  Add-GithubEnv "D256_WIN_SSH_KEY=$key"
} catch {
  Write-Host "::error::test sshd setup failed: $_"
  Show-State 'state after the failure'
  try { Save-SshdLog } catch { Write-Host "(sshd.log was not saved: $_)" }
  exit 1
}
