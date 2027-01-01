#!/bin/sh
# Test-only sshd. MODE: password | kbdint | 2fa | silent ... Credentials: see README.md (test data only).
set -e
if [ "$MODE" = silent ]; then
  # A host that gives no answer at all (not "refused", not "unreachable", on any network): nobody takes the connections
  # of this port and its queue is full, so the kernel drops every further SYN.
  exec perl -MSocket -e '
    socket(my $s, PF_INET, SOCK_STREAM, 0) or die $!;
    setsockopt($s, SOL_SOCKET, SO_REUSEADDR, 1);
    bind($s, sockaddr_in(22, INADDR_ANY)) or die $!;
    listen($s, 0) or die $!;
    socket(my $c, PF_INET, SOCK_STREAM, 0) or die $!;
    connect($c, sockaddr_in(22, INADDR_LOOPBACK)) or die $!;
    $SIG{TERM} = sub { exit 0 };
    sleep 3600 while 1;'
fi
# Fresh host keys per container (the package generates keys at image build time, which would make
# every container identical): sshd-otherkey must differ from sshd-password.
rm -f /etc/ssh/ssh_host_*
ssh-keygen -A
useradd -m -s /bin/bash tester 2>/dev/null || true
echo "tester:${TESTER_PASS:-testpass}" | chpasswd   # TESTER_PASS: the closed target of the jump host tests has its own password
useradd -m -s /bin/bash otheruser 2>/dev/null || true
echo 'otheruser:otherpass' | chpasswd

H=/home/tester
# the terminal tests expect the stock coloured prompt and the "Last login" greeting
rm -f "$H/.hushlogin" "$H/.bash_aliases"
mkdir -p "$H/zone/dir with spaces" "$H/zone/ro_dir" "$H/zone/empty" /protected
echo hi > "$H/zone/file with spaces.txt"; echo hi > "$H/zone/юникод-файл.txt"
echo hi > "$H/zone/-dash.txt"; echo hi > "$H/zone/it's \$weird *name.txt"
printf 'bad\n' > "$H/zone/$(printf 'bad\377name')"
printf 'a\r\nb\r\n' > "$H/zone/crlf.txt"
printf '\357\273\277bom\n' > "$H/zone/bom.txt"
printf 'no newline' > "$H/zone/nonl.txt"
head -c 4096 /dev/urandom > "$H/zone/binary.bin"
echo secret > /protected/a.txt; echo secret2 > /protected/b.txt
ln -sfn /protected "$H/zone/link_to_protected"
ln -sfn . "$H/zone/loop"
echo x > "$H/zone/other_owner.txt"; chown otheruser "$H/zone/other_owner.txt"
chown -R tester:tester "$H/zone/dir with spaces" "$H/zone/empty"
chmod 555 "$H/zone/ro_dir"; chown tester "$H/zone/ro_dir"
chown tester:tester "$H"/zone/*.txt "$H"/zone/*.bin 2>/dev/null || true
chown otheruser "$H/zone/other_owner.txt"
(cd /protected && sha256sum * > /protected.sha256)
# 10 000 files for listing/virtualization tests
mkdir -p "$H/zone/many" && (cd "$H/zone/many" && seq 1 10000 | sed 's/^/f/' | xargs touch) && chown -R tester:tester "$H/zone/many"

# For the folder size tests (password mode):
# - a user whose shell and commands (du, ps, cat) are those of BusyBox;
# - a du that never finishes on a folder named slow-du-*: it runs the real du over and over, as on a tree that takes
#   minutes to read (a tree of that size cannot be made at every start of the container).
slow_du() { # $1: where the wrapper goes, $2: the real du
  printf '%s\n' '#!/bin/sh' 'for last; do :; done' \
    "case \"\$last\" in */slow-du-*) while :; do $2 -skx -- \"\$last\" >/dev/null 2>&1; done ;; esac" \
    "exec $2 \"\$@\"" > "$1"
  chmod 755 "$1"
}
if [ "$MODE" = password ]; then
  mkdir -p /opt/busybox/bin && /bin/busybox --install -s /opt/busybox/bin
  rm -f /opt/busybox/bin/du
  slow_du /opt/busybox/bin/du '/bin/busybox du'
  slow_du /usr/local/bin/du /usr/bin/du
  # BusyBox ash runs its own du whatever PATH says: for the slow folders the wrapper is put into the script itself
  cat > /usr/local/bin/busybox-shell <<'SH'
#!/bin/sh
export PATH=/opt/busybox/bin:$PATH
if [ "$1" = -c ]; then
  case "$2" in
    "sh -c '"*slow-du-*) set -- -c "sh -c 'du() { exec /opt/busybox/bin/du \"\$@\"; }; ${2#sh -c \'}" ;;
  esac
fi
exec /bin/busybox sh "$@"
SH
  chmod 755 /usr/local/bin/busybox-shell
  useradd -m -s /usr/local/bin/busybox-shell busybox 2>/dev/null || true
  echo "busybox:testpass" | chpasswd
fi

C=/etc/ssh/sshd_config.d/test.conf
{ echo "PubkeyAuthentication no"; echo "PermitRootLogin no"; echo "LogLevel VERBOSE"; echo "MaxAuthTries 6"; } > $C
case "$MODE" in
  nosftp)
    # like a server where SFTP is disabled: the SFTP subsystem is removed, the shell still works
    sed -i "/^Subsystem/d" /etc/ssh/sshd_config
    echo "PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no" >> $C ;;
  noenv)
    # a server that accepts no environment variables from the client (no AcceptEnv LC_*): the built-in terminal's marker is refused
    sed -i '/^AcceptEnv/d' /etc/ssh/sshd_config
    echo "PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no" >> $C ;;
  password) sed -i 's/PermitRootLogin no/PermitRootLogin yes/' $C; echo 'root:rootpass' | chpasswd   # test-only: lets tests check "su - user" without a password prompt
    echo "PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no" >> $C ;;
  key)
    # key login (test keys are generated at start into the shared /testkeys volume); the password stays allowed
    # so that "key rejected -> saved password" can be tested too
    sed -i 's/PubkeyAuthentication no/PubkeyAuthentication yes/' $C
    echo "PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no" >> $C
    mkdir -p /testkeys /home/tester/.ssh && rm -f /testkeys/id_*
    cd /testkeys
    ssh-keygen -q -t ed25519 -N '' -f id_ed25519 -C test-ed25519
    ssh-keygen -q -t rsa -b 2048 -N '' -f id_rsa -C test-rsa
    ssh-keygen -q -t rsa -b 2048 -m PEM -N '' -f id_rsa_pem -C test-rsa-pem
    ssh-keygen -q -t ecdsa -N '' -f id_ecdsa -C test-ecdsa
    ssh-keygen -q -t ed25519 -N 'keypass' -f id_enc -C test-encrypted
    ssh-keygen -q -t ed25519 -N '' -f id_other -C not-authorized
    printf 'PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\n' > id_putty.ppk
    cat id_ed25519.pub id_rsa.pub id_rsa_pem.pub id_ecdsa.pub id_enc.pub > /home/tester/.ssh/authorized_keys
    chown -R tester:tester /home/tester/.ssh && chmod 700 /home/tester/.ssh && chmod 600 /home/tester/.ssh/authorized_keys
    # the dev container runs as uid 1000: ssh refuses keys that belong to somebody else or are readable by others
    chown -R 1000:1000 /testkeys && chmod 600 /testkeys/id_* && chmod 644 /testkeys/*.pub
    cd / ;;
  jumpkey)
    # the jump host of the -J tests: password AND the test keys of sshd-key (read from the shared /testkeys volume at
    # every login, so a restart of sshd-key does not leave this server with old keys)
    sed -i 's/PubkeyAuthentication no/PubkeyAuthentication yes/' $C
    echo "PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no
StrictModes no
AuthorizedKeysFile /testkeys/id_ed25519.pub /testkeys/id_rsa.pub" >> $C ;;
  sftponly)
    # SFTP only (no shell, no commands), and without the statvfs extension: the monitor has no disk block there and a
    # folder size is counted by walking over SFTP
    sed -i "/^Subsystem/d" /etc/ssh/sshd_config
    echo "PasswordAuthentication yes
KbdInteractiveAuthentication no
UsePAM no
Subsystem sftp internal-sftp
ForceCommand internal-sftp -P statvfs
Match User otheruser
    ForceCommand /usr/local/bin/hang-sftp" >> $C
    # a disk that hangs: the statvfs of every mount point but / gets no answer, and (as the real sftp-server, which
    # does one request after the other) nothing that comes after it on the same channel is answered either
    cat > /usr/local/bin/hang-sftp <<'PERL'
#!/usr/bin/perl
open(my $s, '|-', '/usr/lib/openssh/sftp-server') or die; binmode $s; binmode STDIN;
sub full { my $n = shift; my $b = ''; while (length($b) < $n) { sysread(STDIN, $b, $n - length($b), length($b)) or exit 0 } $b }
while (1) {
    my $h = full(4); my $p = full(unpack('N', $h));
    if (ord($p) == 200) {
        # only statvfs carries a path here; other extended requests end after the name
        my (undef, undef, $name, $rest) = unpack('C N N/a a*', $p);
        sleep 3600 if $name eq 'statvfs@openssh.com' && unpack('N/a', $rest) ne '/';
    }
    syswrite($s, $h . $p);
}
PERL
    chmod 755 /usr/local/bin/hang-sftp ;;
  kbdint) echo "PasswordAuthentication no
KbdInteractiveAuthentication yes
UsePAM yes" >> $C ;;
  2fa)
    echo "PasswordAuthentication no
KbdInteractiveAuthentication yes
UsePAM yes
AuthenticationMethods keyboard-interactive" >> $C
    # password first, then TOTP ("Verification code:"); secret is test-only
    printf 'auth required pam_unix.so\nauth required pam_google_authenticator.so secret=/etc/ga_secret user=root\n@include common-account\n@include common-session\n' > /etc/pam.d/sshd
    printf 'JBSWY3DPEHPK3PXP\n" TOTP_AUTH\n' > /etc/ga_secret; chmod 600 /etc/ga_secret ;;   # pam_google_authenticator insists on 0400/0600
esac
# Log to a file on a shared volume so tests can count authentication attempts (e.g. "Failed password").
LOG="/var/log/sshtest/${LOG_NAME:-sshd}.log"
mkdir -p /var/log/sshtest && touch "$LOG" && chmod 644 "$LOG"
exec /usr/sbin/sshd -D -E "$LOG"
