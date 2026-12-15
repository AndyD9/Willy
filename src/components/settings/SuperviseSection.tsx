// « Pilotage par un agent CLI » : le serveur MCP local qui laisse Claude Code, Codex, Gemini CLI…
// lancer des sessions, regarder le modèle local, le recadrer et répondre aux autorisations.
import { useEffect, useState } from "react";
import { api, type Settings, type SuperviseInfo } from "../../api";
import { APP_NAME, DEFAULT_SUPERVISE_PORT, MCP_NAME } from "../../appId";
import { Copy } from "../icons";
import { SectionTitle, field } from "./fields";

/** Commande qui ajoute l'app aux serveurs MCP de Claude Code. */
function claudeCommand(port: number, token: string) {
  return `claude mcp add --transport http ${MCP_NAME} http://127.0.0.1:${port}/mcp --header "Authorization: Bearer ${token}"`;
}

export function SuperviseSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  const [info, setInfo] = useState<SuperviseInfo | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    api.superviseInfo().then(setInfo).catch(() => setInfo(null));
  }, []);

  async function copy(text: string) {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  const command = info ? claudeCommand(s.supervise_port, info.token) : "";
  // L'état affiché est celui du serveur au moment de l'ouverture : il suit les réglages enregistrés.
  const changed = info && (info.enabled !== s.supervise_enabled || info.port !== s.supervise_port);

  return (
    <section className="space-y-3">
      <SectionTitle hint="Un agent en ligne de commande fait travailler le modèle local : il lance une session, regarde ce que fait le modèle, le recadre et répond aux demandes d'autorisation. Il passe par son propre compte (abonnement), sans clé d'API.">
        Pilotage par un agent CLI
      </SectionTitle>
      <label className="flex items-start gap-2 text-xs cursor-pointer">
        <input
          type="checkbox"
          className="mt-1"
          checked={s.supervise_enabled}
          onChange={(e) => onChange({ supervise_enabled: e.target.checked })}
        />
        <span>
          Activer le serveur MCP de {APP_NAME}
          <span className="block text-xs text-faint leading-5 mt-1">
            N'écoute que sur cette machine (127.0.0.1) et exige le jeton ci-dessous. L'app doit rester ouverte.
          </span>
        </span>
      </label>
      {s.supervise_enabled && (
        <>
          <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
            <input
              className={field}
              type="number"
              min={1024}
              max={65535}
              value={s.supervise_port}
              onChange={(e) => onChange({ supervise_port: Math.min(65535, Math.max(1024, Number(e.target.value) || DEFAULT_SUPERVISE_PORT)) })}
            />
            <p className="text-xs text-faint leading-5">
              Port.{" "}
              {changed ? (
                "Pris en compte à l'enregistrement."
              ) : info?.error ? (
                <span className="text-bad">{info.error}</span>
              ) : info?.running ? (
                <span className="text-ok">Serveur en route.</span>
              ) : null}
            </p>
          </div>
          {info && (
            <div className="space-y-2">
              <p className="text-xs text-muted">Pour Claude Code, une fois pour toutes :</p>
              <div className="flex items-start gap-2">
                <pre className="selectable flex-1 min-w-0 font-mono text-xs whitespace-pre-wrap break-all border border-line bg-panel px-3 py-2">
                  {command}
                </pre>
                <button className="btn btn-sm shrink-0" onClick={() => copy(command)}>
                  <Copy className="w-3 h-3" /> {copied ? "Copié" : "Copier"}
                </button>
              </div>
              <p className="text-xs text-faint leading-5">
                Pour un autre CLI (Codex, Gemini CLI…) : serveur MCP HTTP à l'adresse{" "}
                <span className="font-mono">http://127.0.0.1:{s.supervise_port}/mcp</span>, avec l'en-tête{" "}
                <span className="font-mono">Authorization: Bearer</span> et le jeton. Qui a ce jeton peut faire
                travailler Willy dans tes projets, commandes comprises.
              </p>
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => api.superviseNewToken().then(setInfo)}
                title="Les agents CLI déjà configurés devront reprendre la commande"
              >
                Nouveau jeton
              </button>
            </div>
          )}
        </>
      )}
    </section>
  );
}
