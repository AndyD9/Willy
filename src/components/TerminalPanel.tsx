import { useEffect, useRef, type MouseEvent as ReactMouseEvent } from "react";
import { listen } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api } from "../api";
import { Cross, Refresh, Terminal as TermIcon } from "./icons";

// Un terminal par session, conservé quand on change de session ou qu'on masque le panneau.
interface Entry {
  term: Terminal;
  fit: FitAddon;
  el: HTMLDivElement;
  id: string | null;
  opened: boolean;
  starting: boolean;
}

const entries = new Map<string, Entry>();
const byId = new Map<string, Entry>();

function decode(b64: string) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

listen<{ id: string; data: string }>("term", ({ payload }) => {
  byId.get(payload.id)?.term.write(decode(payload.data));
});
listen<string>("term-exit", ({ payload }) => {
  const e = byId.get(payload);
  if (!e) return;
  e.term.write("\r\n\x1b[2m[terminal fermé — clique sur ↻ pour en relancer un]\x1b[0m\r\n");
  byId.delete(payload);
  e.id = null;
});

/** Couleur du thème (index.css), pour que le terminal suive les mêmes tokens. */
const token = (name: string) =>
  getComputedStyle(document.documentElement).getPropertyValue(`--color-${name}`).trim();

function entryFor(sessionId: string): Entry {
  let e = entries.get(sessionId);
  if (e) return e;
  const term = new Terminal({
    fontFamily: '"Geist Mono Variable", "SF Mono", Menlo, monospace',
    fontSize: 12,
    lineHeight: 4 / 3, // 16px : reste sur la grille de 4px
    cursorBlink: true,
    allowProposedApi: true,
    scrollback: 5000,
    theme: {
      background: token("bg"),
      foreground: token("fg"),
      cursor: token("accent"),
      selectionBackground: token("accent") + "55",
      black: token("raised"),
      brightBlack: token("faint"),
    },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  const el = document.createElement("div");
  el.style.height = "100%";
  el.style.width = "100%";
  e = { term, fit, el, id: null, opened: false, starting: false };
  const entry = e;
  term.onData((d) => {
    if (entry.id) api.termWrite(entry.id, d);
  });
  term.onResize(({ cols, rows }) => {
    if (entry.id) api.termResize(entry.id, cols, rows);
  });
  entries.set(sessionId, e);
  return e;
}

async function start(sessionId: string, e: Entry) {
  if (e.id || e.starting) return;
  e.starting = true;
  try {
    const id = await api.termOpen(sessionId, e.term.cols, e.term.rows);
    e.id = id;
    byId.set(id, e);
  } catch (err) {
    e.term.write(`\r\n\x1b[31mImpossible d'ouvrir le terminal : ${String(err)}\x1b[0m\r\n`);
  }
  e.starting = false;
}

/** Ferme le terminal d'une session supprimée. */
export function disposeTerminal(sessionId: string) {
  const e = entries.get(sessionId);
  if (!e) return;
  if (e.id) {
    api.termClose(e.id);
    byId.delete(e.id);
  }
  e.term.dispose();
  entries.delete(sessionId);
}

interface Props {
  sessionId: string;
  cwd: string;
  height: number;
  onResizeHeight: (h: number) => void;
  onClose: () => void;
}

export function TerminalPanel({ sessionId, cwd, height, onResizeHeight, onClose }: Props) {
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const container = box.current!;
    const e = entryFor(sessionId);
    container.appendChild(e.el);
    if (!e.opened) {
      e.term.open(e.el);
      e.opened = true;
    }
    const doFit = () => {
      try {
        e.fit.fit();
      } catch {
        /* panneau pas encore mesuré */
      }
    };
    doFit();
    start(sessionId, e);
    e.term.focus();
    const ro = new ResizeObserver(doFit);
    ro.observe(container);
    return () => {
      ro.disconnect();
      if (e.el.parentNode === container) container.removeChild(e.el);
    };
  }, [sessionId]);

  function dragStart(ev: ReactMouseEvent) {
    ev.preventDefault();
    const startY = ev.clientY;
    const startH = height;
    const move = (m: MouseEvent) => onResizeHeight(Math.min(Math.max(startH + startY - m.clientY, 120), window.innerHeight - 220));
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  return (
    <div className="shrink-0 flex flex-col border-t border-line bg-bg" style={{ height }}>
      <div className="h-1 -mt-px cursor-row-resize hover:bg-accent/40" title="Glisser pour redimensionner" onMouseDown={dragStart} />
      <div className="flex items-center gap-2 pl-4 pr-2 h-8 text-xs text-muted border-b border-line">
        <TermIcon />
        <span>Terminal</span>
        <span className="font-mono text-faint truncate">{cwd}</span>
        <button
          className="btn-icon btn-icon-sm ml-auto"
          title="Relancer le terminal"
          aria-label="Relancer le terminal"
          onClick={() => {
            const e = entryFor(sessionId);
            if (e.id) {
              api.termClose(e.id);
              byId.delete(e.id);
              e.id = null;
            }
            e.term.reset();
            start(sessionId, e);
          }}
        >
          <Refresh />
        </button>
        <button
          className="btn-icon btn-icon-sm"
          title="Masquer (le terminal continue de tourner)"
          aria-label="Masquer le terminal"
          onClick={onClose}
        >
          <Cross />
        </button>
      </div>
      <div ref={box} className="flex-1 min-h-0 px-2 py-1" />
    </div>
  );
}
