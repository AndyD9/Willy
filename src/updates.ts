// Mises à jour automatiques : Willy lit le latest.json de la dernière release GitHub,
// télécharge l'installateur signé, l'installe puis redémarre.

import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

export type UpdateState =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "latest" }
  | { kind: "available"; update: Update }
  | { kind: "installing"; update: Update; done: number; total: number | null }
  | { kind: "error"; message: string; update?: Update };

/** Vérification au démarrage (après quelques secondes), puis toutes les 6 heures. */
const FIRST_CHECK_MS = 5000;
const EVERY_MS = 6 * 3600e3;

export function useUpdater() {
  const [state, setState] = useState<UpdateState>({ kind: "idle" });
  const [version, setVersion] = useState("");
  const busy = useRef(false);

  useEffect(() => {
    getVersion().then(setVersion, () => {});
  }, []);

  /** Cherche une mise à jour. `manual` : remonte aussi « à jour » et les erreurs. */
  const lookup = useCallback(async (manual = false): Promise<UpdateState> => {
    if (busy.current) return { kind: "checking" };
    busy.current = true;
    if (manual) setState({ kind: "checking" });
    let next: UpdateState;
    try {
      const update = await check();
      next = update ? { kind: "available", update } : { kind: "latest" };
    } catch (e) {
      next = { kind: "error", message: String(e) };
    }
    busy.current = false;
    // Une vérification automatique qui échoue (hors ligne, pas encore de release) reste discrète.
    if (manual || next.kind === "available") setState(next);
    else setState((cur) => (cur.kind === "checking" ? { kind: "idle" } : cur));
    return next;
  }, []);

  useEffect(() => {
    // En développement, pas de vérification automatique : la version locale n'est pas publiée.
    if (import.meta.env.DEV) return;
    const first = setTimeout(() => lookup(), FIRST_CHECK_MS);
    const every = setInterval(() => lookup(), EVERY_MS);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, [lookup]);

  /** Télécharge, installe et redémarre Willy. */
  const install = useCallback(async (update: Update) => {
    setState({ kind: "installing", update, done: 0, total: null });
    try {
      let done = 0;
      await update.downloadAndInstall((ev) => {
        if (ev.event === "Started") setState({ kind: "installing", update, done: 0, total: ev.data.contentLength ?? null });
        else if (ev.event === "Progress") {
          done += ev.data.chunkLength;
          setState((cur) => (cur.kind === "installing" ? { ...cur, done } : cur));
        }
      });
      // Sous Windows, l'installateur ferme déjà Willy et le relance ; ailleurs on redémarre.
      await relaunch();
    } catch (e) {
      setState({ kind: "error", message: String(e), update });
    }
  }, []);

  const dismiss = useCallback(() => setState({ kind: "idle" }), []);

  return { state, version, lookup, install, dismiss };
}
