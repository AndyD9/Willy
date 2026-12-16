import { useEffect, useState } from "react";
import { api, type Draft, type Engine, type Session } from "../api";
import type { ConfirmOptions } from "../components/Confirm";

interface Options {
  active: Session | null;
  ask: (o: ConfirmOptions) => Promise<boolean>;
  showError: (title: string, e: unknown) => Promise<void>;
  /** Nom du moteur d'une session, pour les questions posées à l'utilisateur. */
  engineName: (s: Session) => string;
  /** Les sessions du lot remplacent la session vide d'où la demande est partie. */
  adoptBatch: (batch: Session[], replaced: Session, first: Draft) => Promise<void>;
  /** Supprime une session sans poser de question. */
  dropSession: (s: Session) => Promise<void>;
  /** Le dossier du projet a changé : ses modifications sont à relire. */
  onMerged: () => void;
}

export type Compare = ReturnType<typeof useCompare>;

/**
 * Une demande, plusieurs moteurs : les moteurs choisis pour la prochaine demande d'une session
 * vide, le lancement du lot, et « Garder » (fusion de la branche d'une session dans le projet).
 */
export function useCompare({ active, ask, showError, engineName, adoptBatch, dropSession, onMerged }: Options) {
  /** Moteurs sur lesquels partira la prochaine demande ; null : pas de comparaison préparée. */
  const [engines, setEngines] = useState<Engine[] | null>(null);
  // Une comparaison se prépare dans une session : en ouvrir une autre l'abandonne.
  useEffect(() => setEngines(null), [active?.id]);

  /** Lance la demande sur les moteurs choisis. Renvoie false si rien n'est parti. */
  async function launch(text: string, attachments: string[]) {
    if (!active || !engines) return false;
    try {
      const message = { text, attachments, sent_id: crypto.randomUUID() };
      await adoptBatch(await api.launchBatch(active.project_id, engines, message), active, message);
      setEngines(null);
      return true;
    } catch (e) {
      await showError("Impossible de lancer la comparaison", e);
      return false;
    }
  }

  /** Garde le travail de cette session, puis propose de supprimer les autres. Renvoie true si c'est fait. */
  async function keep(s: Session) {
    const ok = await ask({
      title: `Garder le travail de ${engineName(s)} ?`,
      message: `Son travail en cours est commité sur ${s.branch}, puis la branche est fusionnée dans la branche courante du projet. En cas de conflit, la fusion est annulée et rien ne change.`,
      confirmLabel: "Garder et fusionner",
    });
    if (!ok) return false;
    let kept;
    try {
      kept = await api.keepSession(s.id);
    } catch (e) {
      await showError("Impossible de garder ce travail", e);
      return false;
    }
    onMerged();
    const n = kept.others.length;
    if (n === 0) {
      await ask({ title: "Travail gardé", message: `${kept.branch} est fusionnée dans ${kept.into}.`, alert: true });
      return true;
    }
    const drop = await ask({
      title: `${kept.branch} est fusionnée dans ${kept.into}`,
      message:
        n === 1
          ? "Supprimer l'autre session de la comparaison ? Son dossier de travail est supprimé, avec ses modifications non commitées. Sa branche est conservée."
          : `Supprimer les ${n} autres sessions de la comparaison ? Leurs dossiers de travail sont supprimés, avec leurs modifications non commitées. Leurs branches sont conservées.`,
      confirmLabel: n === 1 ? "Supprimer l'autre" : "Supprimer les autres",
      danger: true,
    });
    if (drop) for (const other of kept.others) await dropSession(other);
    return true;
  }

  return { engines, setEngines, launch, keep };
}
