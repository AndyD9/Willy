import { useState } from "react";
import { api, type Proposal, type SessionPlan } from "../api";

export type Room = ReturnType<typeof useRoom>;

/** Le choix de l'utilisateur sur les sessions que les bots proposent dans le salon. Le fil se met à jour par les événements du cœur. */
export function useRoom(showError: (title: string, e: unknown) => Promise<void>) {
  /** La proposition ouverte dans sa fenêtre, pour la retoucher avant de la lancer. */
  const [edited, edit] = useState<Proposal | null>(null);
  /** Celle dont la session se prépare (sa copie du dépôt prend parfois quelques secondes). */
  const [launching, setLaunching] = useState<string | null>(null);

  /** `plan` : la proposition retouchée. Sa fenêtre reste ouverte si le lancement échoue. */
  async function launch({ id }: Proposal, plan: SessionPlan | null = null) {
    setLaunching(id);
    try {
      await api.launchProposal(id, plan);
      edit(null);
    } catch (e) {
      showError("Impossible de lancer la session", e);
    } finally {
      setLaunching(null);
    }
  }

  const ignore = ({ id }: Proposal) => api.ignoreProposal(id).catch((e) => showError("Impossible d'ignorer la proposition", e));

  return { edited, edit, launching, launch, ignore };
}
