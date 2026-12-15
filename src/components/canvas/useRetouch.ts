// Retouche d'un cadre du canevas : la conversation avec le script que Willy glisse dans sa page
// (inspect.js), l'élément choisi, les calques, l'annulation et l'enregistrement du HTML retouché.
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../../api";
import { cssTargets, isFromPage, toCss, kebab, type LayerNode, type Picked, type Rect, type ToPage } from "./retouch";

/** Délai après la dernière retouche avant d'enregistrer la page. */
const SAVE_AFTER_MS = 400;

/** Ce qu'une retouche a remplacé, pour l'annuler. */
interface Undo {
  path: string;
  style: string | null;
  text: string | null;
}

export function useRetouch(p: {
  sessionId: string;
  canvas: string | undefined;
  frameOf: (id: string) => HTMLIFrameElement | undefined;
  /** Version du fichier du cadre, telle que le canevas l'a lue du disque. */
  versionOf: (id: string) => number | undefined;
  onError: (title: string, e: unknown) => void;
}) {
  const [active, setActive] = useState<string | null>(null);
  const [picked, setPicked] = useState<Picked | null>(null);
  const [hover, setHover] = useState<Rect | null>(null);
  const [layers, setLayers] = useState<LayerNode[]>([]);
  const [scripted, setScripted] = useState(false);
  const [undoCount, setUndoCount] = useState(0);
  const undos = useRef<Undo[]>([]);
  const timer = useRef<number | undefined>(undefined);
  /** Une retouche n'est pas encore enregistrée. */
  const dirty = useRef(false);
  /** Quitter la retouche dès que la page est enregistrée. */
  const leaving = useRef(false);
  /** Version de chaque fichier que la retouche vient d'écrire : la page affichée est déjà à jour. */
  const saved = useRef<Record<string, number>>({});
  const props = useRef(p);
  props.current = p;

  const post = useCallback((id: string, m: ToPage) => props.current.frameOf(id)?.contentWindow?.postMessage({ willy: "app", ...m }, "*"), []);

  const reset = useCallback(() => {
    window.clearTimeout(timer.current);
    dirty.current = false;
    leaving.current = false;
    undos.current = [];
    setUndoCount(0);
    setPicked(null);
    setHover(null);
    setLayers([]);
    setScripted(false);
  }, []);

  const start = useCallback(
    (id: string) => {
      reset();
      setActive(id);
    },
    [reset],
  );

  /** Termine la retouche, après avoir enregistré ce qui ne l'est pas encore. */
  const stop = useCallback(() => {
    if (!active) return;
    if (dirty.current) {
      leaving.current = true;
      window.clearTimeout(timer.current);
      post(active, { type: "serialize" });
      return;
    }
    post(active, { type: "mode", on: false });
    reset();
    setActive(null);
  }, [active, post, reset]);

  const scheduleSave = useCallback(() => {
    if (!active) return;
    dirty.current = true;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => post(active, { type: "serialize" }), SAVE_AFTER_MS);
  }, [active, post]);

  // Messages de la page en retouche (et d'elle seule).
  useEffect(() => {
    if (!active) return;
    const onMessage = (e: MessageEvent) => {
      if (!isFromPage(e.data) || e.source !== props.current.frameOf(active)?.contentWindow) return;
      const m = e.data;
      if (m.type === "ready") {
        // La page s'est (re)chargée, par exemple parce que l'agent a réécrit le cadre : ce qui était
        // choisi et les annulations portaient sur l'ancienne page.
        if (leaving.current) {
          reset();
          setActive(null);
          return;
        }
        reset();
        post(active, { type: "mode", on: true });
      }
      else if (m.type === "hover") setHover(m.rect);
      else if (m.type === "select") setPicked(m);
      else if (m.type === "tree") {
        setLayers(m.nodes);
        setScripted(m.scripted);
      } else if (m.type === "html") {
        const { sessionId, canvas, onError, versionOf } = props.current;
        if (!canvas) return;
        dirty.current = false;
        // Dernière version connue du fichier : la nôtre, ou celle du disque si l'agent l'a changé depuis.
        const base = Math.max(saved.current[active] ?? 0, versionOf(active) ?? 0);
        api.canvasSave(sessionId, canvas, active, m.html, base).then(
          (version) => {
            saved.current[active] = version;
            if (leaving.current) {
              reset();
              setActive(null);
            }
          },
          (err) => {
            leaving.current = false;
            onError("Impossible d'enregistrer la retouche", err);
          },
        );
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [active, post, reset]);

  const remember = (u: Undo) => {
    undos.current.push(u);
    setUndoCount(undos.current.length);
  };

  const style = (key: string, typed: string) => {
    if (!active || !picked) return;
    remember({ path: picked.path, style: picked.inline, text: null });
    for (const [prop, value] of cssTargets(key, toCss(kebab(key), typed), picked.styles)) post(active, { type: "style", path: picked.path, prop, value });
    scheduleSave();
  };

  const text = (value: string) => {
    if (!active || !picked || picked.text == null) return;
    remember({ path: picked.path, style: picked.inline, text: picked.text });
    post(active, { type: "text", path: picked.path, value });
    scheduleSave();
  };

  const undo = () => {
    const last = undos.current.pop();
    setUndoCount(undos.current.length);
    if (!active || !last) return;
    post(active, { type: "restore", ...last });
    scheduleSave();
  };

  // Le canevas ou la session change : la retouche s'arrête là (ce qui est enregistré le reste).
  useEffect(() => {
    reset();
    setActive(null);
  }, [p.sessionId, p.canvas, reset]);

  return {
    active,
    start,
    stop,
    picked,
    hover,
    layers,
    scripted,
    pick: (path: string) => active && post(active, { type: "select", path }),
    style,
    text,
    undo,
    canUndo: undoCount > 0,
    /** Version que la retouche a écrite pour ce cadre : inutile de recharger sa page. */
    savedVersion: (id: string) => saved.current[id],
  };
}
