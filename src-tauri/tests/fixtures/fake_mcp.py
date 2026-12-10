# Faux serveur MCP (stdio) pour les tests de Willy.
import json, os, sys

MANY = os.environ.get("FAKE_MCP_MANY") == "1"

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

def tools():
    t = [
        {"name": "echo", "description": "Repeat the given text.", "annotations": {"readOnlyHint": True},
         "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}},
        {"name": "write_note", "description": "Write a note in the notebook.",
         "inputSchema": {"type": "object", "properties": {"note": {"type": "string"}}}},
        {"name": "crash", "description": "Stop the server.", "inputSchema": {"type": "object"}},
    ]
    if MANY:
        t += [{"name": f"weather_{i}", "description": f"Weather forecast for city number {i}.",
               "inputSchema": {"type": "object"}} for i in range(10)]
    return t

for line in sys.stdin:
    msg = json.loads(line)
    method, mid = msg.get("method"), msg.get("id")
    if mid is None:
        continue
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
              "serverInfo": {"name": "fake", "version": "1.0"}}})
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": mid, "result": {"tools": tools()}})
    elif method == "tools/call":
        name, args = msg["params"]["name"], msg["params"].get("arguments") or {}
        if name == "crash":
            sys.exit(0)
        if name == "echo":
            content = [{"type": "text", "text": args.get("text", "")}]
            if args.get("picture"):
                content.append({"type": "image", "mimeType": "image/png", "data": args["picture"]})
            send({"jsonrpc": "2.0", "id": mid, "result": {"content": content}})
        elif name == "write_note" and args.get("note"):
            send({"jsonrpc": "2.0", "id": mid, "result": {"content": [{"type": "text", "text": "noted: " + args["note"]}]}})
        else:
            send({"jsonrpc": "2.0", "id": mid, "result": {"isError": True, "content": [{"type": "text", "text": "missing note"}]}})
    else:
        send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "unknown"}})
