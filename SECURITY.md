# Security policy

assh runs commands on remote hosts, installs an agent there and moves files
between machines, so security reports are taken seriously.

## Supported versions

Only the latest release receives security fixes.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability
reporting instead: on the repository page, open **Security** and choose
**Report a vulnerability**. Include the assh version, both operating systems,
and the steps to reproduce.

You will get an acknowledgement within seven days. Once a fix is released,
the advisory is published and you are credited unless you prefer otherwise.

## Scope

Reports of particular interest:

- injection into commands that assh runs on the server or locally;
- access to the agent socket, runtime directory or uploaded files by another
  user of the same machine;
- installation or update of the remote agent that can be redirected or
  tampered with;
- terminal escape sequences that make assh act on the user's behalf.

Out of scope: weaknesses of OpenSSH itself or of the SSH configuration assh
is asked to use.
