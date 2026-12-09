import { useEffect, useRef, type MouseEvent as ReactMouseEvent } from "react";
import { api } from "../api";
import { bind, dispose, entryFor, mount, stop, type TermEntry } from "../terminals";
import { Cross, Refresh, Terminal as TermIcon } from "./icons";

/** Le shell de la session, conservé quand on change de session ou qu'on masque le panneau. */
function shellFor(sessionId: string) {
  return entryFor(`shell:${sessionId}`, (e) =>
    e.term.write("\r\n\x1b[2m[terminal fermé — clique sur ↻ pour en relancer un]\x1b[0m\r\n"),
  );
}

async function start(sessionId: string, e: TermEntry) {
  if (e.id || e.starting) return;
  e.starting = true;
  try {
    bind(e, await api.termOpen(sessionId, e.term.cols, e.term.rows));
  } catch (err) {
    e.term.write(`\r\n\x1b[31mImpossible d'ouvrir le terminal : ${String(err)}\x1b[0m\r\n`);
  }
  e.starting = false;
}

/** Ferme le shell d'une session supprimée. */
export function disposeTerminal(sessionId: string) {
  dispose(`shell:${sessionId}`);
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
    const e = shellFor(sessionId);
    const unmount = mount(e, box.current!);
    start(sessionId, e);
    return unmount;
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
            const e = shellFor(sessionId);
            stop(e);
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
