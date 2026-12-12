import type { Supervision } from "../api";
import { files, later, type Draft } from "../appHelpers";
import type { ToolBlock } from "../blocks";
import { Banner } from "./Banner";
import { Gear, ListCheck, Refresh } from "./icons";
import { Kbd } from "./Kbd";
import { PermissionButtons } from "./transcript/Permission";
import { useSpeaker } from "../speaker";

/**
 * Bandeaux au-dessus de la zone de saisie : serveur injoignable, session pilotée par un agent CLI,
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
  queued: Draft | undefined;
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
  return (
    <>
      {p.serverDown && (
        <Banner tone="bad">
          <span className="flex-1 min-w-0 text-muted">
            <span className="text-bad">Serveur de modèles injoignable.</span> Willy réessaie toutes les 15 s.
          </span>
          <button disabled={p.checking} className="btn btn-sm" onClick={p.onRetryServer}>
            <Refresh className="w-3 h-3" /> Réessayer
          </button>
          <button className="btn btn-sm btn-ghost" onClick={p.onOpenSettings}>
            <Gear className="w-3 h-3" /> Réglages
          </button>
        </Banner>
      )}
      {p.supervision && (
        <Banner tone="plain">
          <span className="flex-1 min-w-0 text-muted">
            {p.supervision.active ? (
              <>
                <span className="text-fg">Session pilotée par {p.supervision.by}.</span> Il voit ce que fait le
                modèle, peut le recadrer et répondre aux demandes d'autorisation. Tu peux écrire aussi.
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
      {perm?.permission && (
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
            <PermissionButtons requestId={perm.permission.requestId} toolName={perm.name} />
          </div>
        </Banner>
      )}
      {p.queued && (
        <Banner tone="plain">
          <ListCheck className="text-muted shrink-0" />
          <span className="flex-1 min-w-0 truncate">
            <span className="text-muted">En file, partira à la fin du tour : </span>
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
              <label
                className="flex items-center gap-2 mt-1 text-fg cursor-pointer"
                title={`Remet dans leur état d'avant : ${p.restorable.join(", ")}. Tes propres modifications de ces fichiers seraient perdues. Hors d'un dépôt git, ce qu'une commande du terminal a changé n'est pas couvert.`}
              >
                <input type="checkbox" checked={p.restore} onChange={(e) => p.onRestore(e.target.checked)} />
                Remettre aussi {files(p.restorable.length)} dans {p.restorable.length > 1 ? "leur" : "son"} état d'avant
                <button
                  className="h-6 px-1 text-muted underline hover:text-fg"
                  onClick={(e) => {
                    e.preventDefault();
                    p.onPreviewRestore();
                  }}
                >
                  Voir ce qui change
                </button>
              </label>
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
