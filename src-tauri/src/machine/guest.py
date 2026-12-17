#!/usr/bin/env python3
# willy-guest : l'agent de Willy dans sa machine. L'app réécrit ce fichier dans le dossier
# partagé à chaque démarrage de la machine : ne pas le modifier ici.
#
# Il écoute sur vsock (port PORT). Une connexion = une demande : l'app envoie une ligne JSON,
# willy-guest répond par des lignes JSON. La dernière porte "ok" (true ou false) ; avant elle,
# `exec` envoie la sortie de la commande au fil de l'eau ({"out": "..."}). Fermer la connexion
# arrête la commande en cours.
#
# Il tourne sous l'utilisateur willy, sur son bureau (DISPLAY=:0) : ce qu'il lance s'affiche à
# l'écran de la machine.

import base64
import codecs
import json
import os
import signal
import socket
import subprocess
import sys
import threading
import time

VERSION = "3"
PORT = 7322
# Proxy de la machine : chaque connexion à PROXY_ADDR part à l'app par vsock (port PROXY_PORT),
# qui note le domaine demandé et ouvre la connexion elle-même.
PROXY_ADDR = ("127.0.0.1", 3128)
PROXY_PORT = 7323
HOME = os.path.expanduser("~")
# Au-delà, read refuse : un fichier plus gros se lit par morceaux avec une commande.
READ_MAX = 16 << 20
# Arbre d'accessibilité : nœuds parcourus et lignes rendues au plus, et profondeur.
LOOK_VISITS = 4000
LOOK_LINES = 400
LOOK_DEPTH = 40

# Un service systemd ne reçoit ni la langue de la machine ni son environnement (le proxy) : les
# programmes lancés d'ici les prennent dans ces fichiers, comme la session du bureau.
for path in ("/etc/default/locale", "/etc/environment"):
    try:
        with open(path) as f:
            for line in f:
                key, _, value = line.strip().partition("=")
                if key and value and not key.startswith("#"):
                    os.environ.setdefault(key, value.strip('"'))
    except OSError:
        pass
os.environ.setdefault("DISPLAY", ":0")
os.environ.setdefault("XAUTHORITY", os.path.join(HOME, ".Xauthority"))
os.environ.setdefault("DBUS_SESSION_BUS_ADDRESS", f"unix:path=/run/user/{os.getuid()}/bus")

# Centre à l'écran des éléments du dernier `look`, par numéro : `click` s'en sert.
last_look = {}
look_lock = threading.Lock()


class Done(Exception):
    """La connexion est fermée par l'app."""


def path_of(p):
    p = os.path.expanduser(p or ".")
    return p if os.path.isabs(p) else os.path.join(HOME, p)


def send(conn, obj):
    try:
        conn.sendall((json.dumps(obj, ensure_ascii=False) + "\n").encode())
    except OSError:
        raise Done()


# ---------- commandes ----------


def op_exec(conn, req):
    cmd = req["command"]
    timeout = req.get("timeout")
    proc = subprocess.Popen(
        ["bash", "-lc", cmd],
        cwd=path_of(req.get("cwd")),
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        start_new_session=True,
    )
    gone = threading.Event()

    def kill():
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass

    # L'app ferme la connexion : la commande et sa descendance s'arrêtent.
    def watch():
        try:
            while conn.recv(1024):
                pass
        except OSError:
            pass
        gone.set()
        if proc.poll() is None:
            kill()

    threading.Thread(target=watch, daemon=True).start()

    # La sortie part par morceaux. Un programme laissé en arrière-plan (« chromium & ») garde le
    # tube ouvert : on n'attend pas sa fin, seulement celle de la commande.
    chunks = []
    lock = threading.Lock()

    def pump():
        fd = proc.stdout.fileno()
        while True:
            try:
                b = os.read(fd, 65536)
            except OSError:
                return
            if not b:
                return
            with lock:
                chunks.append(b)

    reader = threading.Thread(target=pump, daemon=True)
    reader.start()

    # Un morceau peut finir au milieu d'une lettre accentuée : le décodeur garde ses octets.
    decoder = codecs.getincrementaldecoder("utf-8")("replace")

    def flush(final=False):
        with lock:
            data = b"".join(chunks)
            chunks.clear()
        text = decoder.decode(data, final)
        if text:
            send(conn, {"out": text})

    start = time.monotonic()
    timed_out = False
    while proc.poll() is None:
        if gone.is_set():
            raise Done()
        if timeout and time.monotonic() - start > timeout:
            kill()
            timed_out = True
            proc.wait()
            break
        flush()
        time.sleep(0.05)
    reader.join(0.3)
    flush(final=True)
    # Tuée par un signal : pas de code de sortie (Python le rend négatif).
    code = proc.returncode if proc.returncode >= 0 else None
    send(conn, {"ok": True, "exit": code, "timeout": timed_out})


# ---------- fichiers ----------


def op_read(conn, req):
    p = path_of(req["path"])
    size = os.path.getsize(p)
    if size > READ_MAX:
        raise ValueError(f"{p} fait {size} octets : trop gros pour une lecture d'un coup")
    with open(p, "rb") as f:
        data = f.read()
    send(conn, {"ok": True, "data": base64.b64encode(data).decode(), "size": size})


def op_write(conn, req):
    p = path_of(req["path"])
    os.makedirs(os.path.dirname(p), exist_ok=True)
    tmp = p + ".willy-tmp"
    with open(tmp, "wb") as f:
        f.write(base64.b64decode(req["data"]))
    os.replace(tmp, p)
    send(conn, {"ok": True})


def op_list(conn, req):
    p = path_of(req.get("path"))
    entries = []
    with os.scandir(p) as it:
        for e in it:
            try:
                is_dir = e.is_dir()
                size = 0 if is_dir else e.stat().st_size
            except OSError:
                is_dir, size = False, 0
            entries.append({"name": e.name, "dir": is_dir, "size": size})
    entries.sort(key=lambda e: (not e["dir"], e["name"].lower()))
    send(conn, {"ok": True, "path": p, "entries": entries})


# ---------- écran et entrées ----------


def op_screenshot(conn, req):
    from io import BytesIO

    from PIL import ImageGrab

    img = ImageGrab.grab(xdisplay=os.environ["DISPLAY"])
    width = req.get("width")
    if width and width < img.width:
        img = img.resize((width, round(img.height * width / img.width)))
    out = BytesIO()
    img.save(out, "PNG", optimize=True)
    send(conn, {"ok": True, "png": base64.b64encode(out.getvalue()).decode(), "width": img.width, "height": img.height})


def xdotool(*args):
    r = subprocess.run(["xdotool", *[str(a) for a in args]], capture_output=True, text=True, timeout=30)
    if r.returncode != 0:
        raise RuntimeError(r.stderr.strip() or f"xdotool a échoué ({r.returncode})")


def point(req):
    """Coordonnées d'un geste : données, ou centre d'un élément du dernier `look`."""
    if "element" in req:
        with look_lock:
            at = last_look.get(int(req["element"]))
        if at is None:
            raise ValueError(f"élément {req['element']} inconnu : relance look")
        return at
    return int(req["x"]), int(req["y"])


def op_input(conn, req):
    action = req["action"]
    if action == "click":
        x, y = point(req)
        xdotool("mousemove", x, y, "click", "--repeat", req.get("count", 1), req.get("button", 1))
    elif action == "scroll":
        x, y = point(req)
        dy = int(req.get("dy", 0))
        if dy:
            xdotool("mousemove", x, y, "click", "--repeat", abs(dy), 5 if dy > 0 else 4)
    elif action == "drag":
        x, y = point(req)
        xdotool("mousemove", x, y, "mousedown", 1, "mousemove", req["to_x"], req["to_y"], "mouseup", 1)
    elif action == "type":
        xdotool("type", "--delay", 8, "--", req["text"])
    elif action == "key":
        xdotool("key", "--", *req["keys"].split())
    else:
        raise ValueError(f"geste inconnu : {action}")
    send(conn, {"ok": True})


# ---------- accessibilité ----------

# Rôles qu'on peut viser : ceux-là sont toujours montrés, même sans nom.
ACTIONABLE = {
    "push button", "toggle button", "check box", "radio button", "menu item", "check menu item",
    "radio menu item", "menu", "entry", "password text", "text", "link", "combo box", "list item",
    "page tab", "slider", "spin button", "tree item", "icon", "table cell", "button",
}
a11y_enabled = False


def enable_a11y():
    """Demande aux applications (Chromium compris) d'exposer leur arbre d'accessibilité."""
    global a11y_enabled
    if not a11y_enabled:
        subprocess.run(
            ["busctl", "--user", "set-property", "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status", "IsEnabled", "b", "true"],
            capture_output=True,
            timeout=5,
        )
        a11y_enabled = True


def op_look(conn, req):
    import pyatspi

    enable_a11y()
    lines, centers, visits = [], {}, 0

    def walk(node, depth):
        nonlocal visits
        if visits >= LOOK_VISITS or len(lines) >= LOOK_LINES or depth > LOOK_DEPTH:
            return
        visits += 1
        try:
            states = node.getState()
            if not states.contains(pyatspi.STATE_SHOWING):
                return
            role = node.getRoleName()
            name = (node.name or "").strip().replace("\n", " ")[:80]
            if role in ACTIONABLE or (name and role not in ("filler", "panel", "section")):
                x, y, w, h = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
                if w > 0 and h > 0:
                    n = len(centers) + 1
                    centers[n] = (x + w // 2, y + h // 2)
                    extra = []
                    if states.contains(pyatspi.STATE_FOCUSED):
                        extra.append("focus")
                    if states.contains(pyatspi.STATE_CHECKED):
                        extra.append("coché")
                    if not states.contains(pyatspi.STATE_ENABLED):
                        extra.append("inactif")
                    tail = f" [{', '.join(extra)}]" if extra else ""
                    label = f' "{name}"' if name else ""
                    lines.append(f"{'  ' * min(depth, 12)}[{n}] {role}{label}{tail}")
            for child in node:
                walk(child, depth + 1)
        except Exception:
            return

    desktop = pyatspi.Registry.getDesktop(0)
    for app in desktop:
        if app is None:
            continue
        windows = [w for w in app if w is not None and w.getState().contains(pyatspi.STATE_SHOWING)]
        if not windows:
            continue
        lines.append(f"Application {app.name}")
        for w in windows:
            walk(w, 1)
    with look_lock:
        last_look.clear()
        last_look.update(centers)
    send(conn, {"ok": True, "text": "\n".join(lines), "elements": len(centers), "truncated": len(lines) >= LOOK_LINES})


# ---------- serveur ----------


def op_stats(conn, req):
    """Mémoire et disque de la machine, pour la barre de l'Assistant ; `sync` vide d'abord les
    écritures en attente sur le disque (avant un instantané)."""
    if req.get("sync"):
        os.sync()
    mem = {}
    with open("/proc/meminfo") as f:
        for line in f:
            key, _, value = line.partition(":")
            mem[key] = int(value.split()[0]) * 1024
    disk = os.statvfs("/")
    send(conn, {
        "ok": True,
        "mem_total": mem.get("MemTotal", 0),
        "mem_used": mem.get("MemTotal", 0) - mem.get("MemAvailable", 0),
        "disk_total": disk.f_blocks * disk.f_frsize,
        "disk_used": (disk.f_blocks - disk.f_bfree) * disk.f_frsize,
    })


def op_hello(conn, req):
    send(conn, {"ok": True, "version": VERSION, "user": os.environ.get("USER", ""), "home": HOME})


OPS = {
    "hello": op_hello,
    "exec": op_exec,
    "read": op_read,
    "write": op_write,
    "list": op_list,
    "screenshot": op_screenshot,
    "input": op_input,
    "look": op_look,
    "stats": op_stats,
}


def handle(conn):
    with conn:
        try:
            buf = b""
            while b"\n" not in buf:
                b = conn.recv(65536)
                if not b:
                    return
                buf += b
            req = json.loads(buf.split(b"\n", 1)[0])
            op = OPS.get(req.get("op"))
            if op is None:
                raise ValueError(f"opération inconnue : {req.get('op')}")
            op(conn, req)
        except Done:
            return
        except Exception as e:
            try:
                send(conn, {"ok": False, "error": f"{type(e).__name__}: {e}"})
            except Done:
                pass


# ---------- proxy ----------


def pipe(src, dst):
    """Recopie src dans dst jusqu'à sa fin, puis ferme l'écriture de dst."""
    try:
        while True:
            b = src.recv(65536)
            if not b:
                break
            dst.sendall(b)
    except OSError:
        pass
    finally:
        try:
            dst.shutdown(socket.SHUT_WR)
        except OSError:
            pass


def relay(client):
    with client:
        try:
            host = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
            host.connect((socket.VMADDR_CID_HOST, PROXY_PORT))
        except OSError:
            return
        with host:
            back = threading.Thread(target=pipe, args=(host, client), daemon=True)
            back.start()
            pipe(client, host)
            back.join()


def proxy():
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(PROXY_ADDR)
    srv.listen(64)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=relay, args=(conn,), daemon=True).start()


def main():
    threading.Thread(target=proxy, daemon=True).start()
    srv = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
    srv.bind((socket.VMADDR_CID_ANY, PORT))
    srv.listen(16)
    print(f"willy-guest {VERSION} écoute sur vsock:{PORT}", file=sys.stderr, flush=True)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=handle, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    main()
