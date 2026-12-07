import type { Draft } from "../appHelpers";
import type { ToolBlock } from "../blocks";
import { Banner } from "./Banner";
import { Gear, ListCheck, Refresh } from "./icons";
import { Kbd } from "./Kbd";
import { PermissionButtons } from "./transcript/Permission";

/** Bandeaux au-dessus de la zone de saisie : serveur injoignable, accord attendu, message en file, modification. */
export function SessionBanners(p: {
  serverDown: boolean;
  checking: boolean;
  onRetryServer: () => void;
  onOpenSettings: () => void;
  pending: ToolBlock | null;
  queued: Draft | undefined;
  onCancelQueued: () => void;
  editing: boolean;
}) {
  const perm = p.pending;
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
      {perm?.permission && (
        <Banner tone="ask">
          <span className="flex-1 min-w-0 truncate">
            Willy attend ton accord : <span className="text-link">{perm.permission.title}</span>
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
      {p.editing && (
        <Banner tone="plain">
          <span className="flex-1 min-w-0 text-muted">
            <span className="text-fg">Modification de ton dernier message.</span> À l'envoi, la suite de la
            conversation est remplacée ; les fichiers déjà modifiés restent tels quels.
          </span>
          <span className="flex items-center gap-2 text-faint">
            <Kbd>Échap</Kbd> pour annuler
          </span>
        </Banner>
      )}
    </>
  );
}
