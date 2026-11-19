#!/usr/bin/env python3
"""Opt-in live test. Deploys a temporary rootless native agent and cleans up in finally.

Usage: python3 scripts/test-real-ssh.py --host eveo
Requires Unix, Python 3 for the test fixture only, and key/agent authentication.
"""
import argparse
import json
import os
from pathlib import Path
import pty
import re
import shlex
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
import uuid


def eventually(fn, timeout=20):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        try:
            value = fn()
            if value:
                return value
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            last = error
        time.sleep(0.15)
    raise AssertionError(f"Timed out: {last}")


class Workspace:
    def __init__(self, args):
        self.output = bytearray()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ["TERM"] = "xterm-256color"
            # The checks below match the Portuguese interface text.
            os.environ["ASSH_LANG"] = "pt-BR"
            os.execv(str(args[0]), [str(a) for a in args])
        # Explicit window size makes the terminal path match real terminal use.
        import fcntl
        import struct
        import termios
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 35, 140, 0, 0))
        self.thread = threading.Thread(target=self.read, daemon=True)
        self.thread.start()
        try:
            eventually(lambda: b"dashboard" in self.output or b"Ctrl+B" in self.output)
        except BaseException:
            self.close()
            raise

    def read(self):
        try:
            while True:
                data = os.read(self.fd, 65536)
                if not data:
                    break
                self.output.extend(data)
        except OSError:
            pass

    def send(self, text):
        os.write(self.fd, text)

    def close(self):
        if self.pid is None:
            return
        pid = self.pid
        try:
            self.send(b"\0d")
            time.sleep(0.25)
            self.send(b"q")
            eventually(lambda: os.waitpid(pid, os.WNOHANG)[0], timeout=8)
        except (OSError, AssertionError):
            os.kill(pid, signal.SIGTERM)
            os.waitpid(pid, 0)
        finally:
            self.pid = None
            os.close(self.fd)


RELAY = '''import os, select, socket, sys
sock = socket.create_connection((sys.argv[1], int(sys.argv[2])), timeout=10)
sock.settimeout(None)
while not os.path.exists(sys.argv[3]):
    ready, _, _ = select.select([sock, sys.stdin.buffer], [], [], 0.05)
    for source in ready:
        data = sock.recv(65536) if source is sock else os.read(0, 65536)
        if not data: sys.exit(0)
        if source is sock:
            sys.stdout.buffer.write(data)
            sys.stdout.buffer.flush()
        else: sock.sendall(data)
'''



def main():
    # This script predates the access password and the sealed vault: it does
    # not type a password, and it reads sessions.json and tunnels.json, which
    # no longer exist. Until it is ported it stops here instead of hanging at
    # the password prompt. The same behaviour is covered without a server by
    # the integration tests in tests/it/.
    sys.exit(
        "test-real-ssh.py has not been ported to the access password and the "
        "sealed vault yet; see the comment at the top of main()."
    )
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", required=True)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/assh"))
    parser.add_argument("--native-clipboard", action="store_true")
    options = parser.parse_args()
    binary = options.binary.resolve()
    assert binary.is_file(), "Build the bundled client first"
    assert options.host and not options.host.startswith("-")
    token = uuid.uuid4().hex
    remote_root = "/tmp/assh-e2e-" + token
    remote_binary = remote_root + "/bin/assh"
    runtime = remote_root + "/runtime"
    session = None
    extra_sessions=[]
    workspace = None
    http_pid = None
    agent_pid = None
    remote_upload = None
    remote_drag = None
    mirror_blocker=None
    mirror_spare=None
    ssh = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", "-o", "ControlMaster=no", "-o", "ControlPath=none", "-o", "ClearAllForwardings=yes", "-o", "RemoteCommand=none", "-o", "SessionType=default", options.host]

    def remote(command, check=True):
        return subprocess.run(ssh + [command], capture_output=True, text=True, timeout=12, check=check).stdout.strip()

    def states():
        return json.loads(remote(f"{remote_binary} agent --runtime {runtime} list"))

    def state():
        return next((value for value in states() if value["name"] == session), {})

    def client():
        return state().get("connections", [])

    effective = subprocess.run(["ssh", "-G", options.host], capture_output=True, text=True, check=True).stdout
    assert not re.search(r"^(proxyjump|proxycommand) ", effective, re.M), "The test relay requires a directly reachable alias"
    try:
        assert remote("id -u") != "0", "Use a non-root alias to validate rootless execution"
        print("PASS non-root SSH authentication", flush=True)
        with tempfile.TemporaryDirectory(prefix="assh-real-") as temp:
            root = Path(temp)
            config = root / "config.toml"
            config.write_text(f"remote_binary = {json.dumps(remote_binary)}\nremote_runtime = {json.dumps(runtime)}\n")
            args = [binary, "--config", config, "--state-dir", root / "state"]

            def cli(*command):
                return subprocess.run([str(a) for a in args + list(command)], capture_output=True, text=True, check=True).stdout.strip()

            remote("mkdir -p " + shlex.quote(remote_root))
            assert remote(f"if [ -e {remote_binary} ]; then echo exists; else echo missing; fi") == "missing"
            # Run the client alone, with no neighboring agent binary or source tree.
            import shutil
            isolated=root/"isolated"
            isolated.mkdir()
            client_executable=isolated/"assh"
            shutil.copy2(binary,client_executable)
            args[0]=client_executable
            server = f"""import http.server
class Handler(http.server.BaseHTTPRequestHandler):
 def do_GET(self):
  self.send_response(200); self.end_headers(); self.wfile.write(b"{token}")
 def log_message(self,*args): pass
server=http.server.HTTPServer(("127.0.0.1",0),Handler)
print("ASSH_PORT="+str(server.server_port),flush=True)
server.serve_forever()
"""
            bootstrap = f"""import subprocess
log=open({remote_root + '/http.log'!r},'w')
p=subprocess.Popen(['python3','-u','-c',{server!r}],stdin=subprocess.DEVNULL,stdout=log,stderr=log,start_new_session=True)
print(p.pid)
"""
            for attempt in range(50):
                http_pid = remote("python3 -c " + shlex.quote(bootstrap))
                port = eventually(lambda: re.search(r"ASSH_PORT=(\d+)", remote(f"cat {remote_root}/http.log"))).group(1)
                mirror_blocker=socket.socket()
                mirror_spare=socket.socket()
                try:
                    assert int(port)<65535
                    mirror_blocker.bind(("127.0.0.1",int(port)))
                    mirror_blocker.listen(1)
                    mirror_spare.bind(("127.0.0.1",int(port)+1))
                    mirror_spare.listen(1)
                    break
                except (OSError,AssertionError):
                    mirror_blocker.close();mirror_spare.close()
                    remote(f"kill {int(http_pid)}",check=False)
            else:
                raise AssertionError("Could not reserve a pair of local mirror test ports")
            relay = root / "relay.py"
            relay.write_text(RELAY)
            drop = root / "drop"
            ssh_config = root / "ssh_config"
            ssh_config.write_text(f"Host {options.host}\n  ProxyCommand {shlex.quote(sys.executable)} -u {shlex.quote(str(relay))} %h %p {shlex.quote(str(drop))}\nInclude \"{Path.home() / '.ssh/config'}\"\n")
            with socket.socket() as reserved:
                reserved.bind(("127.0.0.1", 0))
                local_port = reserved.getsockname()[1]
            config.write_text(config.read_text() + f"""ssh_config = {json.dumps(str(ssh_config))}
keep_alive_seconds = 1
keep_alive_count = 2
reconnect_max_seconds = 2
[[tunnels]]
name = "e2e-http"
host = {json.dumps(options.host)}
kind = "local"
forward = "127.0.0.1:{local_port}:127.0.0.1:{port}"
""")
            workspace = Workspace(args + ["connect",options.host,"--name","assh-e2e-"+token])
            history = root / "state/sessions.json"
            session = eventually(lambda: json.loads(history.read_text())[0]["name"])
            first_client = eventually(client)
            print("PASS automatic installation on first connection from a single client binary", flush=True)
            first_pid = state()["pid"]
            installation_inode=remote(f"stat -c %i {remote_binary}")
            agent_pid = remote(f"cat {runtime}/agent.pid")
            workspace.send(f"export ASSH_TEST_TOKEN={token}\nprintf 'TOKEN=%s\\n' \"$ASSH_TEST_TOKEN\"\n".encode())
            eventually(lambda: ("TOKEN=" + token).encode() in workspace.output)
            eventually(lambda: b"Ctrl+B" in workspace.output and b"renomear" in workspace.output)
            workspace.send(f"stty size > {remote_root}/size\n".encode())
            eventually(lambda: remote(f"cat {remote_root}/size")=="29 140")
            workspace.send(b"\x02")
            eventually(lambda: b"PREFIXO ATIVO" in workspace.output)
            workspace.send(b"\x02")  # Cancel the pending prefix without leaving the shell.
            import fcntl, struct, termios
            fcntl.ioctl(workspace.fd,termios.TIOCSWINSZ,struct.pack("HHHH",28,100,0,0))
            time.sleep(0.3)
            workspace.send(f"stty size > {remote_root}/resized\n".encode())
            eventually(lambda: remote(f"cat {remote_root}/resized")=="22 100")
            print("PASS persistent shortcut footer, prefix hint, and remote PTY size on resize",flush=True)

            # A real raw-mode remote application must receive only application
            # coordinates, even when the local mouse sequence is fragmented.
            mouse_script = '''import os, sys, termios, tty
old = termios.tcgetattr(0)
try:
    tty.setraw(0)
    os.write(1, b"\\x1b[?1000h\\x1b[?1006hMOUSE_READY")
    data = b""
    while len(data) < 11:
        data += os.read(0, 11-len(data))
    open(sys.argv[1], "w").write(data.hex())
finally:
    os.write(1, b"\\x1b[?1000l\\x1b[?1006l")
    termios.tcsetattr(0, termios.TCSANOW, old)
'''
            remote(f"cat > {remote_root}/mouse.py <<'ASSH_MOUSE_TEST'\n{mouse_script}\nASSH_MOUSE_TEST")
            offset = len(workspace.output)
            workspace.send(f"python3 {remote_root}/mouse.py {remote_root}/mouse-result\n".encode())
            eventually(lambda: b"MOUSE_READY" in workspace.output[offset:])
            workspace.send(b"\x1b[<64;")
            workspace.send(b"10;6M")
            eventually(lambda: remote(f"cat {remote_root}/mouse-result") == b"\x1b[<64;10;3M".hex())
            offset = len(workspace.output)
            workspace.send(b"i=0; while [ $i -lt 80 ]; do printf 'Historico SSH: linha %s\\n' \"$i\"; i=$((i+1)); done\n")
            eventually(lambda: b"Historico SSH: linha 79" in workspace.output[offset:])
            workspace.send(b"\x1b[<64;10;6M")
            eventually(lambda: "HISTÓRICO".encode() in workspace.output[offset:])
            if os.environ.get("ASSH_CAPTURE_SCROLL"):
                Path(os.environ["ASSH_CAPTURE_SCROLL"]).write_bytes(workspace.output)
            offset = len(workspace.output)
            workspace.send(b"\x02m")
            eventually(lambda: "SELEÇÃO".encode() in workspace.output[offset:])
            if os.environ.get("ASSH_CAPTURE_SELECTION"):
                Path(os.environ["ASSH_CAPTURE_SELECTION"]).write_bytes(workspace.output)
            offset = len(workspace.output)
            workspace.send(b"\x1b")
            eventually(lambda: b"SSH ativo" in workspace.output[offset:])
            workspace.send(f"printf ok > {remote_root}/after-scroll\n".encode())
            eventually(lambda: remote(f"cat {remote_root}/after-scroll") == "ok")
            print("PASS real SSH mouse forwarding, isolated history scroll, local selection, and live resume",flush=True)

            def tunnel_works():
                opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                with opener.open(f"http://127.0.0.1:{local_port}/", timeout=2) as response:
                    return response.read().decode() == token

            eventually(tunnel_works)
            # Verify native graphics/clipboard protocol bytes on the real SSH path.
            osc = b"\x1b]52;c;YXNzaC10ZXN0\x07"
            graphics = b"\x1b_Gi=31;OK\x1b\\"
            workspace.send(b"printf '\\033]52;c;YXNzaC10ZXN0\\007\\033_Gi=31;OK\\033\\\\'\n")
            eventually(lambda: osc in workspace.output and graphics in workspace.output)
            print("PASS native terminal and exact OSC52/graphics bytes through real SSH", flush=True)
            drop.touch()
            time.sleep(0.6)
            drop.unlink()
            new_client = eventually(lambda: (value if (value := client()) and value != first_client else None))
            eventually(tunnel_works)
            assert state()["pid"] == first_pid
            previous = len(workspace.output)
            workspace.send(b"printf 'TOKEN=%s\\n' \"$ASSH_TEST_TOKEN\"\n")
            eventually(lambda: ("TOKEN=" + token).encode() in workspace.output[previous:])
            print("PASS automatic native session and tunnel reconnect; same PID and shell environment", flush=True)

            # Arbitrary binary bytes, including NULs; compare the full round trip.
            payload = root / "file with spaces.bin"
            payload.write_bytes(bytes(range(256)) * 4096)
            remote_upload = cli("upload", options.host, payload)
            downloaded = Path(cli("download", options.host, remote_upload))
            try:
                assert downloaded.read_bytes() == payload.read_bytes()
            finally:
                downloaded.unlink(missing_ok=True)
                downloaded.parent.rmdir()
            print("PASS binary upload/download round trip (1 MiB, all byte values, filename with spaces)", flush=True)

            # A bracketed paste of a local file must insert an uploaded remote path.
            command = "p="
            workspace.send(command.encode())
            workspace.send(b"\x1b[200~" + shlex.quote(str(payload)).encode() + b"\x1b[201~")
            workspace.send(("; printf '%s\\n' \"$p\" > " + remote_root + "/drag-path; test -f \"$p\" && printf 'DRAG_UPLOAD_OK\\n'\n").encode())
            eventually(lambda: re.search(rb"(?:\r|\n)DRAG_UPLOAD_OK\r?\n", workspace.output))
            remote_drag=remote(f"cat {remote_root}/drag-path")
            print("PASS bracketed file paste uploads and inserts a valid remote path", flush=True)
            # Rename locally: preserve the remote ID, PID and current client connection.
            rename_client=client()
            workspace.send(b"\x02,")
            eventually(lambda: b"Nome da aba" in workspace.output)
            workspace.send("Banco principal\n".encode())
            eventually(lambda: json.loads(history.read_text())[0].get("title")=="Banco principal")
            assert state()["pid"]==first_pid and client()==rename_client
            eventually(lambda: b"Aba 1 de 1: Banco principal" in workspace.output)
            # Cleared output must not be replayed when returning to this tab.
            workspace.send(f"printf '\\nOLD_REPLAY_{token}\\n'; printf '\\033[2J\\033[HCURRENT_VIEW_{token}\\n'\n".encode())
            eventually(lambda: f"CURRENT_VIEW_{token}\r\n".encode() in workspace.output)
            # Create another tab and use the previously ambiguous slash shortcut.
            workspace.send(b"\x02d")
            time.sleep(0.25)
            workspace.send(b"n")
            eventually(lambda: len(json.loads(history.read_text()))==2)
            second=json.loads(history.read_text())[1]["name"]
            extra_sessions.append(second)
            eventually(lambda: any(value["name"]==second and value["clients"] for value in states()))
            eventually(lambda: b"Aba 2 de 2:" in workspace.output)
            offset=len(workspace.output)
            workspace.send(b"\x02/")
            eventually(client)
            eventually(lambda: b"Aba 1 de 2: Banco principal" in workspace.output[offset:])
            assert client()==rename_client, "tab switching must reuse its live SSH transport"
            assert f"OLD_REPLAY_{token}".encode() not in workspace.output[offset:], "cleared history replayed"
            eventually(lambda: f"CURRENT_VIEW_{token}".encode() in workspace.output[offset:])
            if os.environ.get("ASSH_CAPTURE_RESUME"):
                Path(os.environ["ASSH_CAPTURE_RESUME"]).write_bytes(workspace.output[offset:])
            workspace.send(b"\x021")
            workspace.send(f"printf same > {remote_root}/same-tab\n".encode())
            eventually(lambda: remote(f"cat {remote_root}/same-tab")=="same")
            assert client()==rename_client, "selecting the current tab must not reattach"
            workspace.send(b"\x02z")
            workspace.send(f"printf ok > {remote_root}/no-leak\n".encode())
            eventually(lambda: remote(f"cat {remote_root}/no-leak")=="ok")
            print("PASS title rename and tab switching reuse SSH; current viewport restored without history replay; current tab is a no-op; unknown prefix stays local",flush=True)
            # Create a mirror exclusively through the UI; no tunnel config editing.
            mirror_spare.close();mirror_spare=None
            workspace.send(b"\x02t")
            eventually(lambda: b"Porta no servidor:" in workspace.output)
            workspace.send(str(port).encode()+b"\r")
            tunnel_history=root/"state/tunnels.json"
            eventually(lambda: json.loads(tunnel_history.read_text())[0].get("local_port")==int(port)+1)
            def mirror_works():
                opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
                with opener.open(f"http://127.0.0.1:{int(port)+1}/",timeout=2) as response:
                    return response.read().decode()==token
            eventually(mirror_works)
            workspace.send(b" ")
            eventually(lambda: json.loads(tunnel_history.read_text())[0]["enabled"] is False)
            workspace.send(b" ")
            eventually(mirror_works)
            print("PASS UI-only mirror creation: occupied original port falls back to port+1; pause/resume saved",flush=True)
            workspace.close()
            workspace = None
            eventually(lambda: not client())
            assert state()["pid"] == first_pid
            mirror_blocker.close();mirror_blocker=None
            workspace = Workspace(args)
            eventually(lambda: client())
            assert json.loads(history.read_text())[0]["name"] == session
            assert json.loads(history.read_text())[0]["title"]=="Banco principal"
            workspace.send(b"1")
            previous=len(workspace.output)
            eventually(lambda: b"Aba 1 de 2: Banco principal" in workspace.output[previous:])
            assert state()["pid"] == first_pid
            eventually(tunnel_works)
            assert remote(f"stat -c %i {remote_binary}")==installation_inode, "existing agent binary should not be reinstalled"
            print("PASS app restart restores native session and tunnel without reinstalling", flush=True)
            eventually(mirror_works)
            assert json.loads(tunnel_history.read_text())[0]["local_port"]==int(port)+1
            print("PASS mirror auto-restored on the same chosen port after restart, even after original port becomes free",flush=True)
            # Ctrl+D ends the shell; unlike dashboard detach, its tab must disappear.
            workspace.send(b"\x022")
            eventually(lambda: any(value["name"]==second and value["clients"] for value in states()))
            workspace.send(b"\x04")
            eventually(lambda: any(value["name"]==second and value["ended"] for value in states()))
            eventually(lambda: len(json.loads(history.read_text()))==1)
            assert json.loads(history.read_text())[0]["name"]==session
            assert state()["pid"]==first_pid
            print("PASS Ctrl+D ends the remote shell and removes its saved tab; dashboard detach preserves the other session",flush=True)
            workspace.close()
            workspace = None
            # Migrate stale history produced by older clients: the agent already
            # knows this shell ended, even if attaching it would fail with EPIPE.
            stale = json.loads(history.read_text())
            stale.append({"host":options.host,"name":second,"title":"Encerrada antiga"})
            history.write_text(json.dumps(stale))
            workspace = Workspace(args)
            eventually(client)
            eventually(lambda: len(json.loads(history.read_text()))==1)
            assert json.loads(history.read_text())[0]["name"]==session
            print("PASS stale closed tab removed using agent state, while the surviving remote shell keeps its PID",flush=True)
            workspace.close()
            workspace = None
            if options.native_clipboard:
                env=os.environ.copy()
                env["ASSH_LIVE_CONFIG"]=str(config)
                env["ASSH_LIVE_HOST"]=options.host
                subprocess.run(["cargo","test","--locked","live_private_clipboard","--","--ignored"],env=env,check=True)
                print("PASS native macOS private clipboard: image/files over real SSH, pixel-perfect image round trip",flush=True)
    finally:
        if mirror_blocker: mirror_blocker.close()
        if mirror_spare: mirror_spare.close()
        if workspace and sys.exc_info()[0]:
            print("DEBUG terminal tail:", repr(bytes(workspace.output[-2500:])), flush=True)
        if workspace:
            workspace.close()
        for target in ([session] if session else [])+extra_sessions:
            remote(f"{remote_binary} agent --runtime {runtime} kill {target}", check=False)
        if not agent_pid:
            candidate=remote(f"cat {runtime}/agent.pid 2>/dev/null",check=False)
            if candidate.isdigit(): agent_pid=candidate
        if agent_pid:
            remote(f"kill {int(agent_pid)}", check=False)
        if http_pid:
            remote(f"kill {int(http_pid)}", check=False)
        for uploaded in [remote_upload,remote_drag]:
            if uploaded:
                remote("rm -f -- " + shlex.quote(uploaded) + "; rmdir -- " + shlex.quote(str(Path(uploaded).parent)), check=False)
        remote("rm -rf -- " + shlex.quote(remote_root), check=False)
        print("CLEANUP temporary native agent, session, server and files removed", flush=True)


if __name__ == "__main__":
    main()
