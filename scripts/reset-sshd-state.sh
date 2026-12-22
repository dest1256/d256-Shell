#!/bin/bash
# Run on the HOST. The test sshd containers keep their state between runs. The Rust rewrite's screenshot capture
# (rust/parity/capture) writes ~/.hushlogin and ~/.bash_aliases (a fixed prompt) and ref-demo/ into the home of
# `tester`: with them the terminal tests of this app (coloured prompt, "Last login" greeting) fail.
# The duplication test of this app appends a cursor-position query to ~/.profile and restores it afterwards; a test that
# was killed half way leaves it there, and then every login floods the terminal: removed here too.
# This removes that debris; nothing else (no images, volumes or containers) is touched.
for c in password kbdint 2fa otherkey nosftp key jump inner; do
  docker exec "devcontainer-sshd-$c-1" sh -c 'rm -rf /home/tester/.hushlogin /home/tester/.bash_aliases /home/tester/ref-demo /tmp/.profile.bak; sed -i "/6n/d" /home/tester/.profile' 2>/dev/null && echo "sshd-$c: clean"
done
