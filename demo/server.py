import http.server, json, os, subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEMO = Path(__file__).resolve().parent
KERNEL = ROOT / "target/aarch64-unknown-none/release/nova-kernel"
DTB = DEMO / "virt.dtb"
PORT = int(os.environ.get("PORT", "8080"))

def ensure_dtb():
    if not DTB.exists():
        subprocess.run(
            ["qemu-system-aarch64", "-machine", f"virt,dumpdtb={DTB}", "-cpu", "cortex-a57", "-m", "512M"],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/":
            data = (DEMO / "index.html").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(data)
        elif self.path == "/run":
            try:
                if not KERNEL.exists():
                    out = f"ERROR: Kernel bulunamadi: {KERNEL}\nOnce: cargo build --release"
                else:
                    ensure_dtb()
                    log = DEMO / "boot.log"
                    cmd = f'timeout -k 1s 4s qemu-system-aarch64 -machine virt -cpu cortex-a57 -m 512M -nographic -device loader,file="{DTB}",addr=0x44000000 -kernel "{KERNEL}" > "{log}" 2>&1'
                    subprocess.run(cmd, shell=True, stdin=subprocess.DEVNULL)
                    raw = log.read_text(errors="replace")
                    lines = [l for l in raw.splitlines() if "terminating on signal 15" not in l]
                    out = "\n".join(lines) or "(bos cikti)"
            except Exception as e:
                out = f"ERROR: {e}"
            body = json.dumps({"output": out}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_error(404)

print(f"Nova-os demo ready on http://localhost:{PORT}", flush=True)
http.server.ThreadingHTTPServer(("0.0.0.0", PORT), Handler).serve_forever()
