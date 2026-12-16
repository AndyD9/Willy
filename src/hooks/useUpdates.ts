import type { RefObject } from "react";
import type { SessionView } from "../blocks";
import type { ConfirmOptions } from "../components/Confirm";
import { useUpdater } from "../updates";

/** Les mises à jour, et les questions qu'elles posent à l'utilisateur. */
export function useUpdates(views: RefObject<Map<string, SessionView>>, ask: (o: ConfirmOptions) => Promise<boolean>) {
  const { state, version, lookup, install, dismiss } = useUpdater();

  async function installUpdate() {
    const update = state.kind === "available" || state.kind === "error" ? state.update : undefined;
    if (!update) return;
    const busy = [...views.current.values()].filter((v) => v.running).length;
    if (busy > 0) {
      const ok = await ask({
        title: `Installer Willy ${update.version} maintenant ?`,
        message: `${busy} session${busy > 1 ? "s travaillent" : " travaille"} encore : Willy va redémarrer et les interrompre.`,
        confirmLabel: "Installer et redémarrer",
        danger: true,
      });
      if (!ok) return;
    }
    install(update);
  }

  async function checkForUpdates() {
    const r = await lookup(true);
    if (r.kind === "latest") await ask({ title: "Willy est à jour", message: `Tu as la dernière version (${version}).`, alert: true });
    else if (r.kind === "error") await ask({ title: "Impossible de vérifier les mises à jour", message: r.message, alert: true });
  }

  return { state, version, dismiss, installUpdate, checkForUpdates };
}
