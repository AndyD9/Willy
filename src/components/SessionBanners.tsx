import type { Draft, Supervision } from "../api";
import { later } from "../appHelpers";
import type { ToolBlock } from "../blocks";
import { Banner } from "./Banner";
import { Gear, ListCheck, Refresh } from "./icons";
import { Kbd } from "./Kbd";
import { RestoreChoice } from "./RestoreChoice";
import { PermissionButtons } from "./transcript/Permission";
import { useSpeaker, whenQueuedLeaves } from "../speaker";
import { useOnScreen } from "../hooks/useOnScreen";

/**
 * Bandeaux au-dessus de la zone de saisie : serveur injoignable, session pilotée par un agent CLI ou par le superviseur du salon,
 * accord attendu, message en file, modification.
 */
export function SessionBanners(p: {
  supervision: Supervision | null;
  onSetSupervision: (active: boolean) => void;
  serverDown: boolean;
  checking: boolean;
  onRetryServer: () => void;
  onOpenSettings: () => void;
  pending: ToolBlock | null;
  queued: Draft | null;
  onCancelQueued: () => void;
  /** Messages envoyés après celui qu'on modifie (0 : c'est le dernier) ; null : aucune modification en cours. */
  editing: number | null;
  /** Fichiers écrits par l'agent depuis le message qu'on modifie, que Willy peut remettre en état. */
  restorable: string[];
  /** L'utilisateur a demandé de les restaurer à l'envoi. */
  restore: boolean;
  onRestore: (restore: boolean) => void;
  /** Voir ce que la restauration changerait. */
  onPreviewRestore: () => void;
  /** Envoyer la nouvelle version dans une session à part, en gardant celle-ci entière (absent si impossible). */
  onFork?: () => void;
}) {
  const perm = p.pending;
  const speaker = useSpeaker();
  const request = perm?.permission?.requestId;
  // La carte du fil suffit tant qu'on voit ses boutons : ce rappel sert quand on a remonté le fil.
  const answerable = useOnScreen(request, () => document.getElementById(`perm-${request}`)?.lastElementChild);
  return (
    <>
      {p.serverDown && (
        <Banner tone="bad">
          <span className="flex-1 min-w-0 text-muted">
            <span className="text-bad">Serveur de modèles injoignable.</span> Willy réessaie toutes les 15 s.
          </span>
          <button disabled={p.checking} className="btn btn-sm" onClick={p.onRetryServer}>
            <Refresh className="size-3" /> Réessayer
          </button>
          <button className="btn btn-sm btn-ghost" onClick={p.onOpenSettings}>
            <Gear className="size-3" /> Réglages
          </button>
        </Banner>
      )}
      {p.supervision && (
        <Banner tone="plain">
          <span className="flex-1 min-w-0 text-muted">
            {p.supervision.active ? (
              <>
                <span className="text-fg">Session pilotée par {p.supervision.by}.</span> Il suit ce qui s'y passe, peut y écrire
                et, si tu l'as permis, répondre aux demandes d'accord. Tu peux écrire aussi.
              </>
            ) : (
              <>
                <span className="text-fg">Tu as repris la main.</span> {p.supervision.by} ne peut plus agir sur
                cette session.
              </>
            )}
          </span>
          <button className="btn btn-sm" onClick={() => p.onSetSupervision(!p.supervision!.active)}>
            {p.supervision.active ? "Reprendre la main" : `Rendre la main à ${p.supervision.by}`}
          </button>
        </Banner>
      )}
      {perm?.permission && !answerable && (
        <Banner tone="ask">
          <span className="flex-1 min-w-0 truncate">
            {speaker.name} attend ton accord : <span className="font-mono">{perm.permission.title}</span>
          </span>
          <button
            className="btn btn-sm btn-ghost"
            onClick={() =>
              document
                .getElementById(`perm-${perm.permission!.requestId}`)
                ?.scrollIntoView({ behavior: "smooth", block: "center" })
            }
          >
            Voir le détail
          </button>
          <div className="w-full">
            <PermissionButtons requestId={perm.permission.requestId} toolName={perm.name} rounded="rounded-sm" />
          </div>
        </Banner>
      )}
      {p.queued && (
        <Banner tone="plain">
          <ListCheck className="text-muted shrink-0" />
          <span className="flex-1 min-w-0 truncate">
            <span className="text-muted">En attente, {whenQueuedLeaves(speaker)} : </span>
            {p.queued.text}
          </span>
          <button className="btn btn-sm btn-ghost hover:text-bad" onClick={p.onCancelQueued}>
            Annuler
          </button>
        </Banner>
      )}
      {p.editing !== null && (
        <Banner tone="plain">
          <span className="flex-1 min-w-0 text-muted">
            <span className="text-fg">
              {p.editing === 0 ? "Modification de ton dernier message." : "Modification d'un message plus ancien."}
            </span>{" "}
            À l'envoi, {p.editing === 0 ? "la suite de la conversation est remplacée" : `la conversation reprend de là : ${later(p.editing)} sont retirés du fil`}
            {p.restorable.length === 0 && " ; les fichiers déjà modifiés restent tels quels"}.
            {p.restorable.length > 0 && (
              <RestoreChoice restorable={p.restorable} restore={p.restore} onRestore={p.onRestore} onPreview={p.onPreviewRestore} />
            )}
          </span>
          <span className="flex items-center gap-2 text-faint">
            {p.onFork && (
              <button
                className="btn btn-sm btn-ghost"
                title="Ouvre une session neuve qui reprend la conversation jusqu'à ce message. Celle-ci reste entière ; les fichiers ne bougent pas."
                onClick={p.onFork}
              >
                Reprendre dans une nouvelle session
              </button>
            )}
            <Kbd>Échap</Kbd> pour annuler
          </span>
        </Banner>
      )}
    </>
  );
}
