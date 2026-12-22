# GitHub Actions, Windows runner: a TEST OpenSSH server on the runner itself (127.0.0.1) with a throw-away user, for the Windows
# tests of d256 Shell. Nothing else is contacted. The password is random, masked in the log and handed to the next steps only
# through the job environment (GITHUB_ENV); the private key stays in the runner's temp folder.
$ErrorActionPreference = 'Stop'
if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
  Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
}
$pw = -join ((48..57) + (65..90) + (97..122) | Get-Random -Count 24 | ForEach-Object { [char]$_ }) + 'aA1!'
Write-Host "::add-mask::$pw"
net user d256test $pw /add | Out-Null
$home_ = 'C:\Users\d256test'
New-Item -ItemType Directory -Force "$home_\.ssh" | Out-Null
$key = Join-Path $env:RUNNER_TEMP 'd256test_key'
ssh-keygen -q -t ed25519 -N '""' -f $key
Copy-Item "$key.pub" "$home_\.ssh\authorized_keys"
icacls "$home_" /grant "d256test:(OI)(CI)F" /T | Out-Null
icacls "$home_\.ssh\authorized_keys" /inheritance:r /grant "d256test:F" "SYSTEM:F" "Administrators:F" | Out-Null
# the private key is for the current (runner) user only, as OpenSSH wants it
icacls $key /inheritance:r /grant:r "$($env:USERNAME):F" | Out-Null
$cfg = 'C:\ProgramData\ssh\sshd_config'
if (-not (Test-Path $cfg)) { Start-Service sshd; Stop-Service sshd }
Add-Content $cfg "`nPasswordAuthentication yes`nPubkeyAuthentication yes`nAllowUsers d256test`n"
Set-Service sshd -StartupType Manual
Start-Service sshd
Get-Service sshd

# The monitor of the program reads /proc through SFTP. The remote here is Windows, so copies of real Linux /proc files
# (scripts/ci/proc) are put into C:\proc, where the SFTP of the Windows sshd finds them as /proc/...: the login, the sftp
# process and the parsing are the real ones, the numbers are fixed.
$src = Join-Path $PSScriptRoot 'proc'
New-Item -ItemType Directory -Force 'C:\proc\net' | Out-Null
Copy-Item "$src\*" 'C:\proc' -Recurse -Force
icacls 'C:\proc' /grant "d256test:(OI)(CI)R" /T | Out-Null

"D256_WIN_SSH_USER=d256test" | Out-File -Append -Encoding utf8 $env:GITHUB_ENV
"D256_WIN_SSH_PASS=$pw" | Out-File -Append -Encoding utf8 $env:GITHUB_ENV
"D256_WIN_SSH_KEY=$key" | Out-File -Append -Encoding utf8 $env:GITHUB_ENV
