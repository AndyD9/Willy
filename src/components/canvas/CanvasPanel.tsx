// Canevas de design, à côté du fil : les cadres HTML/CSS que l'agent dessine (`canvas_frame`),
// posés sur un plan qu'on fait glisser et qu'on zoome. Un clic choisit un cadre, qu'on déplace ou
// redimensionne ; un double clic le retouche, à la manière de Figma : on choisit un élément de sa
// page (ou un calque) et le panneau de droite change ses propriétés (voir useRetouch).
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type CanvasFrame, type CanvasOverview } from "../../api";
import { Cross, External, Eye, Frames, Quote } from "../icons";
import { SelectBox } from "../SelectBox";
import { dragEdge } from "../../resize";
import { fit, toScreen, zoomAt, type Box, type View } from "./geometry";
import { Inspector } from "./Inspector";
import { useRetouch } from "./useRetouch";

/** Largeur la plus étroite, et celle qui reste toujours à la session à côté (`min-w-80` dans App). */
const MIN_WIDTH = "18rem";
const SESSION_MIN = "20rem";

interface Props {
  sessionId: string;
  overview: CanvasOverview | null;
  /** En rem. */
  width: number;
  onResizeWidth: (w: number) => void;
  onClose: () => void;
  /** Cite un cadre dans la zone de saisie, pour en parler à l'agent. */
  onQuote: (text: string) => void;
  /** Un cadre a été déplacé ou redimensionné : relire le canevas. */
  onPlaced: () => void;
  onError: (title: string, e: unknown) => void;
}

/** Ce qu'un glissé en cours fait : déplacer la vue, un cadre, ou changer sa taille. */
type Drag =
  | { kind: "pan"; startX: number; startY: number; view: View }
  | { kind: "move" | "resize"; id: string; startX: number; startY: number; box: Box; moved: boolean };

/** Le canevas le plus récemment modifié : celui où l'agent travaille. */
function latest(overview: CanvasOverview) {
  const recent = (c: CanvasOverview["canvases"][number]) => Math.max(0, ...c.frames.map((f) => f.version));
  return [...overview.canvases].sort((a, b) => recent(b) - recent(a))[0];
}

const box = (f: CanvasFrame): Box => ({ x: f.x, y: f.y, width: f.width, height: f.height });

export function CanvasPanel({ sessionId, overview, width, onResizeWidth, onClose, onQuote, onPlaced, onError }: Props) {
  const viewport = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [chosen, setChosen] = useState<string | null>(null);
  const [view, setView] = useState<View>({ x: 48, y: 48, zoom: 1 });
  const [selected, setSelected] = useState<string | null>(null);
  const [interacting, setInteracting] = useState<string | null>(null);
  /** Place d'un cadre en train d'être déplacé, ou en attente d'être relue du disque. */
  const [placed, setPlaced] = useState<Record<string, Box>>({});
  const drag = useRef<Drag | null>(null);
  /** Vue de chaque canevas, et nombre de cadres au dernier ajustement. */
  const views = useRef(new Map<string, { view: View; count: number }>());
  const iframes = useRef(new Map<string, HTMLIFrameElement>());
  /** Version de la page affichée par chaque cadre. */
  const shown = useRef<Record<string, number>>({});

  const canvas = overview && (overview.canvases.find((c) => c.name === chosen) ?? latest(overview));
  const frames = canvas?.frames ?? [];
  const boxOf = (f: CanvasFrame) => placed[f.id] ?? box(f);
  const retouch = useRetouch({
    sessionId,
    canvas: canvas?.name,
    frameOf: (id) => iframes.current.get(id),
    versionOf: (id) => frames.find((f) => f.id === id)?.version,
    onError,
  });
  const current = frames.find((f) => f.id === selected);
  const retouchRef = useRef(retouch);
  retouchRef.current = retouch;

  // Une page se recharge quand son fichier change, sauf si c'est la retouche qui vient de l'écrire.
  for (const f of frames) if (retouch.savedVersion(f.id) !== f.version) shown.current[f.id] = f.version;

  // Taille du panneau, pour ajuster la vue.
  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ width: el.clientWidth, height: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Chaque canevas garde sa vue ; elle s'ajuste à son ouverture et quand un cadre arrive ou part.
  useEffect(() => {
    if (!canvas || size.width === 0) return;
    const saved = views.current.get(canvas.name);
    if (saved && saved.count === canvas.frames.length) {
      setView(saved.view);
      return;
    }
    const next = fit(canvas.frames.map(box), size.width, size.height);
    views.current.set(canvas.name, { view: next, count: canvas.frames.length });
    setView(next);
  }, [canvas?.name, canvas?.frames.length, size.width > 0]);

  // La vue suit les déplacements et zooms de l'utilisateur, une fois le canevas ajusté.
  useEffect(() => {
    const saved = canvas && views.current.get(canvas.name);
    if (saved) saved.view = view;
  }, [view, canvas]);

  // Les places relues du disque remplacent celles gardées pendant l'enregistrement.
  useEffect(() => setPlaced({}), [overview]);
  useEffect(() => {
    setSelected(null);
    setInteracting(null);
  }, [sessionId, canvas?.name]);

  // Molette : défiler déplace la vue ; avec Ctrl ou ⌘ (ou en pinçant le pavé), elle zoome sous le curseur.
  useEffect(() => {
    const el = viewport.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      if (e.ctrlKey || e.metaKey) setView((v) => zoomAt(v, v.zoom * Math.exp(-e.deltaY * 0.01), e.clientX - r.left, e.clientY - r.top));
      else setView((v) => ({ ...v, x: v.x - e.deltaX, y: v.y - e.deltaY }));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, []);

  // Échap quitte l'interaction ou la retouche ; ⌘Z (Ctrl+Z) annule la dernière retouche, hors d'un champ.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName);
      const r = retouchRef.current;
      if (e.key === "Escape" && !typing) {
        setInteracting(null);
        r.stop();
      }
      if (r.active && !typing && e.key === "z" && (e.metaKey || e.ctrlKey) && !e.shiftKey) {
        e.preventDefault();
        r.undo();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  function onPointerMove(e: ReactPointerEvent) {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.startX;
    const dy = e.clientY - d.startY;
    if (d.kind === "pan") {
      setView({ ...d.view, x: d.view.x + dx, y: d.view.y + dy });
      return;
    }
    if (!d.moved && Math.hypot(dx, dy) < 3) return;
    if (!d.moved) viewport.current?.setPointerCapture(e.pointerId);
    d.moved = true;
    const k = 1 / view.zoom;
    const next =
      d.kind === "move"
        ? { ...d.box, x: Math.round(d.box.x + dx * k), y: Math.round(d.box.y + dy * k) }
        : { ...d.box, width: Math.max(120, Math.round(d.box.width + dx * k)), height: Math.max(120, Math.round(d.box.height + dy * k)) };
    setPlaced((p) => ({ ...p, [d.id]: next }));
  }

  function onPointerUp() {
    const d = drag.current;
    drag.current = null;
    if (!d || d.kind === "pan" || !d.moved || !canvas) return;
    const at = placed[d.id];
    if (at) place(d.id, at);
  }

  function startPan(e: ReactPointerEvent) {
    if (e.button !== 0) return;
    setSelected(null);
    setInteracting(null);
    retouch.stop();
    drag.current = { kind: "pan", startX: e.clientX, startY: e.clientY, view };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function startFrame(e: ReactPointerEvent, f: CanvasFrame, kind: "move" | "resize") {
    if (e.button !== 0) return;
    e.stopPropagation();
    setSelected(f.id);
    if (interacting !== f.id) setInteracting(null);
    if (retouch.active && retouch.active !== f.id) retouch.stop();
    // Capturé seulement une fois le glissé commencé : un double clic doit encore atteindre le cadre.
    drag.current = { kind, id: f.id, startX: e.clientX, startY: e.clientY, box: boxOf(f), moved: false };
  }

  function place(id: string, at: Box) {
    if (!canvas) return;
    setPlaced((p) => ({ ...p, [id]: at }));
    api.canvasPlace(sessionId, canvas.name, id, at).then(onPlaced, (e) => {
      setPlaced(({ [id]: _, ...rest }) => rest);
      onError("Impossible de déplacer le cadre", e);
    });
  }

  const zoomBy = (factor: number) => setView((v) => zoomAt(v, v.zoom * factor, size.width / 2, size.height / 2));
  const url = (f: CanvasFrame) => `${overview!.base_url}/${canvas!.name}/${f.id}.html`;

  return (
    <div className="@container relative shrink-0 min-h-0 flex flex-col border-l border-line bg-bg overflow-hidden" style={{ width: `clamp(${MIN_WIDTH}, ${width}rem, calc(100% - ${SESSION_MIN}))` }}>
      <div className="absolute inset-y-0 left-0 w-1 z-20 cursor-col-resize hover:bg-fg/40" title="Glisser pour redimensionner" onMouseDown={(e) => dragEdge(e, "x", onResizeWidth)} />
      <div className="h-12 shrink-0 flex items-center gap-1 px-2 border-b border-line text-xs">
        {/* Étroit, l'en-tête garde le zoom et la fermeture. */}
        <span className="hidden @sm:flex items-center gap-2 px-2 text-muted">
          <Frames /> Design
        </span>
        {overview && overview.canvases.length > 1 ? (
          <SelectBox
            compact
            box="min-w-0 max-w-48"
            aria-label="Canevas"
            className="h-8 rounded-md bg-transparent text-xs text-muted hover:text-fg hover:bg-hover"
            value={canvas?.name}
            onChange={(e) => setChosen(e.target.value)}
          >
            {overview.canvases.map((c) => (
              <option key={c.name}>{c.name}</option>
            ))}
          </SelectBox>
        ) : (
          canvas && <span className="cell hidden @sm:flex min-w-0 font-mono">{canvas.name}</span>
        )}
        <span className="ml-auto flex items-center gap-1">
          <button className="cell" title="Dézoomer (Ctrl + molette)" aria-label="Dézoomer" onClick={() => zoomBy(1 / 1.25)}>
            −
          </button>
          <button className="cell font-mono w-16 justify-center" title="Taille réelle" onClick={() => setView((v) => zoomAt(v, 1, size.width / 2, size.height / 2))}>
            {Math.round(view.zoom * 100)} %
          </button>
          <button className="cell" title="Zoomer (Ctrl + molette)" aria-label="Zoomer" onClick={() => zoomBy(1.25)}>
            +
          </button>
          <button className="cell" disabled={frames.length === 0} onClick={() => setView(fit(frames.map(boxOf), size.width, size.height))}>
            Ajuster
          </button>
          <button className="cell" title="Masquer le canevas" aria-label="Masquer le canevas" onClick={onClose}>
            <Cross />
          </button>
        </span>
      </div>

      {canvas?.error && (
        <p role="alert" className="shrink-0 px-3 py-2 rule-b bg-bad/5 text-xs text-bad selectable">
          Ce canevas ne se lit pas, ses cadres ne sont pas affichés : {canvas.error}
        </p>
      )}

      {/* Étroit, l'inspecteur passe sous le plan. */}
      <div className="flex-1 min-h-0 flex flex-col @xl:flex-row">
      <div
        ref={viewport}
        className="relative flex-1 min-w-0 min-h-0 overflow-hidden select-none"
        style={{
          backgroundImage: "radial-gradient(var(--color-line-strong) 1px, transparent 1px)",
          backgroundSize: `${24 * view.zoom}px ${24 * view.zoom}px`,
          backgroundPosition: `${view.x}px ${view.y}px`,
        }}
        onPointerDown={startPan}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {/* Les pages des cadres, à leur taille réelle, mises à l'échelle avec la vue. */}
        <div
          className="absolute left-0 top-0 origin-top-left pointer-events-none"
          style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.zoom})` }}
        >
          {canvas &&
            frames.map((f) => {
              const b = boxOf(f);
              return (
                <iframe
                  key={f.id}
                  ref={(el) => {
                    if (el) iframes.current.set(f.id, el);
                    else iframes.current.delete(f.id);
                  }}
                  title={f.title || f.id}
                  src={`${url(f)}?v=${shown.current[f.id]}${retouch.active === f.id ? "&inspect=1" : ""}`}
                  sandbox="allow-scripts allow-forms"
                  className={`absolute bg-white border-0 ${interacting === f.id || retouch.active === f.id ? "pointer-events-auto" : ""}`}
                  style={{ left: b.x, top: b.y, width: b.width, height: b.height }}
                />
              );
            })}
        </div>

        {/* Par-dessus, à l'échelle de l'écran : titres, sélection, poignées. */}
        {canvas &&
          frames.map((f) => {
            const s = toScreen(view, boxOf(f));
            const isSelected = selected === f.id;
            const live = interacting === f.id || retouch.active === f.id;
            return (
              // Sur une page active, le calque laisse passer les clics vers elle ; titre et poignée restent prenables.
              // Le cadre choisi passe devant : à petit zoom, ses boutons couvrent le titre du voisin.
              <div key={f.id} className={`absolute pointer-events-none ${isSelected ? "z-10" : ""}`} style={{ left: s.x, top: s.y, width: s.width, height: s.height }}>
                <div
                  className={`absolute bottom-full left-0 mb-1 flex items-center gap-1 text-xs whitespace-nowrap pointer-events-auto ${isSelected ? "bg-bg" : ""}`}
                  style={{ maxWidth: Math.max(s.width, 160) }}
                  onPointerDown={(e) => startFrame(e, f, "move")}
                >
                  <span className={`truncate cursor-default ${isSelected ? "text-fg" : "text-muted"}`} title={`design/${canvas.name}/${f.id}.html · ${f.width}×${f.height}`}>
                    {f.title || f.id}
                  </span>
                  {isSelected && (
                    <>
                      <button
                        className="btn-icon btn-icon-sm"
                        title="Citer ce cadre dans ton message"
                        aria-label="Citer ce cadre"
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={() => onQuote(`Cadre « ${f.title || f.id} » : design/${canvas.name}/${f.id}.html`)}
                      >
                        <Quote />
                      </button>
                      <button
                        className="btn-icon btn-icon-sm"
                        title="Interagir avec la page (cliquer, remplir)"
                        aria-label="Interagir avec la page"
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={() => {
                          retouch.stop();
                          setInteracting(f.id);
                        }}
                      >
                        <Eye />
                      </button>
                      <button
                        className="btn-icon btn-icon-sm"
                        title="Ouvrir dans ton navigateur"
                        aria-label="Ouvrir dans ton navigateur"
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={() => openUrl(url(f)).catch((e) => onError("Impossible d'ouvrir le cadre", e))}
                      >
                        <External />
                      </button>
                    </>
                  )}
                </div>
                <div
                  className={`absolute inset-0 border ${isSelected ? "border-fg" : "border-line hover:border-line-strong"} ${live ? "" : "pointer-events-auto"}`}
                  title={isSelected && !live ? "Double-clic pour retoucher la page" : undefined}
                  onPointerDown={(e) => startFrame(e, f, "move")}
                  onDoubleClick={() => {
                    setInteracting(null);
                    retouch.start(f.id);
                  }}
                />
                {/* Élément survolé et élément choisi dans la page en retouche : l'accent, cerné de sombre, se voit sur toute page. */}
                {retouch.active === f.id &&
                  [retouch.hover, retouch.picked?.rect].map(
                    (r, i) =>
                      r && (
                        <div
                          key={i}
                          className={`absolute pointer-events-none border ring-1 ring-black/40 ${i === 0 ? "border-accent/50" : "border-accent"}`}
                          style={{ left: r.x * view.zoom, top: r.y * view.zoom, width: r.width * view.zoom, height: r.height * view.zoom }}
                        />
                      ),
                  )}
                {isSelected && (
                  <div
                    className="absolute -right-1 -bottom-1 size-2 bg-fg cursor-nwse-resize pointer-events-auto"
                    title="Glisser pour redimensionner"
                    onPointerDown={(e) => startFrame(e, f, "resize")}
                  />
                )}
              </div>
            );
          })}

        {frames.length === 0 && !canvas?.error && (
          <div className="absolute inset-0 flex items-center justify-center p-8 pointer-events-none">
            <p className="max-w-80 text-center text-sm text-muted">
              Aucun cadre pour l'instant. Demande une maquette à Willy : il la dessine ici, un cadre par écran ou par variante.
            </p>
          </div>
        )}
        {interacting && (
          <div className="absolute bottom-4 left-1/2 -translate-x-1/2 px-3 py-1 text-xs bg-raised rounded-lg frame text-muted pointer-events-none">
            Tu interagis avec la page. Échap ou un clic à côté pour revenir.
          </div>
        )}
        {retouch.active && !interacting && (
          <div className="absolute bottom-4 left-1/2 -translate-x-1/2 px-3 py-1 text-xs bg-raised rounded-lg frame text-muted pointer-events-none">
            Retouche : clique un élément de la page. Échap pour terminer.
          </div>
        )}
      </div>
      {current && canvas && (
        <Inspector
          frame={current}
          box={boxOf(current)}
          onPlace={(at) => place(current.id, at)}
          retouching={retouch.active === current.id}
          onRetouch={(on) => {
            setInteracting(null);
            if (on) retouch.start(current.id);
            else retouch.stop();
          }}
          layers={retouch.layers}
          scripted={retouch.scripted}
          picked={retouch.picked}
          onPick={retouch.pick}
          onStyle={retouch.style}
          onText={retouch.text}
          canUndo={retouch.canUndo}
          onUndo={retouch.undo}
        />
      )}
      </div>
    </div>
  );
}
