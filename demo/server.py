import http.server
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parent.parent
DEMO = Path(__file__).resolve().parent
KERNEL = ROOT / "target/aarch64-unknown-none/release/nova-kernel"
DTB = DEMO / "virt.dtb"
PORT = int(os.environ.get("PORT", "8080"))
INFERENCE_LINE = re.compile(r"NMIN inference: class=(\d+) score=(-?\d+)")


def ensure_dtb():
    if not DTB.exists():
        subprocess.run(
            [
                "qemu-system-aarch64",
                "-machine",
                f"virt,dumpdtb={DTB}",
                "-cpu",
                "cortex-a57",
                "-m",
                "512M",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=10,
        )


def parse_input(values):
    if not isinstance(values, list) or len(values) != 4:
        raise ValueError("Exactly four input values are required")
    if any(type(value) is not int or value < -128 or value > 127 for value in values):
        raise ValueError("Each input value must be an integer from -128 to 127")
    return values


def run_qemu(input_file=None):
    ensure_dtb()
    command = [
        "qemu-system-aarch64",
        "-machine",
        "virt",
        "-cpu",
        "cortex-a57",
        "-m",
        "512M",
        "-nographic",
        "-device",
        f"loader,file={DTB},addr=0x44000000",
    ]
    if input_file is not None:
        command.extend(
            ["-device", f"loader,file={input_file},addr=0x43f00000"]
        )
    command.extend(["-kernel", str(KERNEL)])
    try:
        result = subprocess.run(
            ["timeout", "-k", "1s", "4s", *command],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=6,
            check=False,
        )
    except subprocess.TimeoutExpired as error:
        output = error.stdout or b""
        if isinstance(output, bytes):
            output = output.decode(errors="replace")
        raise TimeoutError(f"QEMU exceeded the 6-second execution limit\n{output}") from error
    return result.stdout.decode(errors="replace")


class Handler(http.server.BaseHTTPRequestHandler):
    def send_json(self, status, value):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parsed = urlsplit(self.path)
        if parsed.path == "/":
            data = (DEMO / "index.html").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif parsed.path == "/run" and not parsed.query:
            try:
                if not KERNEL.exists():
                    output = f"ERROR: Kernel bulunamadi: {KERNEL}\nOnce: cargo build --release"
                else:
                    output = run_qemu()
                    output = "\n".join(
                        line
                        for line in output.splitlines()
                        if "terminating on signal 15" not in line
                    ) or "(bos cikti)"
                self.send_json(200, {"output": output})
            except Exception as error:
                self.send_json(500, {"output": f"ERROR: {error}"})
        elif parsed.path == "/api/infer":
            try:
                query = parse_qs(parsed.query, keep_blank_values=True, strict_parsing=True)
                if set(query) != {"x"} or len(query["x"]) != 1:
                    raise ValueError("Provide one x query parameter with four comma-separated values")
                values = query["x"][0].split(",")
                if any(not re.fullmatch(r"-?[0-9]{1,3}", value) for value in values):
                    raise ValueError("Input values must be decimal integers")
                self.handle_inference(parse_input([int(value) for value in values]))
            except ValueError as error:
                self.send_json(400, {"error": str(error)})
            except Exception as error:
                self.send_json(500, {"error": str(error)})
        else:
            self.send_error(404)

    def do_POST(self):
        if urlsplit(self.path).path != "/api/infer":
            self.send_error(404)
            return
        try:
            content_length = self.headers.get("Content-Length")
            if content_length is None or not content_length.isdecimal():
                raise ValueError("Content-Length is required")
            if int(content_length) > 1024:
                raise ValueError("Request body is too large")
            payload = json.loads(self.rfile.read(int(content_length)))
            if not isinstance(payload, dict) or set(payload) != {"input"}:
                raise ValueError("Request JSON must contain only an input array")
            self.handle_inference(parse_input(payload["input"]))
        except (ValueError, json.JSONDecodeError) as error:
            self.send_json(400, {"error": str(error)})
        except Exception as error:
            self.send_json(500, {"error": str(error)})

    def handle_inference(self, values):
        if not KERNEL.exists():
            self.send_json(503, {"error": "Kernel is missing; build it with cargo build --release"})
            return

        input_path = None
        try:
            with tempfile.NamedTemporaryFile(prefix="nova-nmin-", suffix=".bin", delete=False) as file:
                input_path = Path(file.name)
                file.write(b"NMIN" + bytes(value & 0xFF for value in values))
            output = run_qemu(input_path)
        except Exception as error:
            self.send_json(502, {"error": str(error)})
            return
        finally:
            if input_path is not None:
                input_path.unlink(missing_ok=True)

        for line in output.splitlines():
            match = INFERENCE_LINE.search(line)
            if match:
                self.send_json(
                    200,
                    {
                        "class": int(match.group(1)),
                        "score": int(match.group(2)),
                        "log": line,
                    },
                )
                return
        self.send_json(502, {"error": "QEMU did not produce an NMIN inference result", "log": output})


if __name__ == "__main__":
    print(f"Nova-os demo ready on http://localhost:{PORT}", flush=True)
    http.server.ThreadingHTTPServer(("0.0.0.0", PORT), Handler).serve_forever()
