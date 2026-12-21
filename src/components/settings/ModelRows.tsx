// Le modèle d'un bot : lequel, ce que son serveur en dit (contexte, prix), et s'il sait appeler des outils.
import { useEffect, useState, type ReactNode } from "react";
import { api, type Server, type ServerInfo } from "../../api";
import { formatTokens } from "../../appHelpers";
import { Note, Row } from "./fields";
import { priceText } from "./logic";

export function ModelRows({ server, model, tools, onTools, children }: {
  /** Celui qui le sert, et son nom ; null tant que le bot suit l'agent principal : rien à en dire ici. */
  server: Server | null;
  model: string;
  /** Réponse de son serveur ou du dernier essai ; null : on ne sait pas. */
  tools: boolean | null;
  onTools: (tools: boolean) => void;
  /** Le choix du modèle. */
  children: ReactNode;
}) {
  const [info, setInfo] = useState<ServerInfo | null>(null);
  const [trying, setTrying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    setInfo(null);
    setError(null);
    if (server) api.serverInfo(server, model).then((i) => !left && setInfo(i), () => {});
    return () => {
      left = true;
    };
  }, [server?.id, server?.base_url, server?.key, model]);

  async function check(server: Server) {
    setTrying(true);
    setError(null);
    try {
      onTools(await api.tryTools(server, model));
    } catch (e) {
      setError(`Essai impossible : ${String(e)}`);
    } finally {
      setTrying(false);
    }
  }

  const told = info?.tools ?? null;
  const known = told ?? tools;
  const facts = [info?.context_window && `Contexte ${formatTokens(info.context_window)}`, info?.price && priceText(info.price)].filter(Boolean);
  return (
    <>
      <Row label="Modèle" desc={facts.length > 0 && facts.join(" · ")}>
        {children}
      </Row>
      {server && info && (
        <Row
          label="Fichiers et outils"
          desc={known === null ? "Son serveur ne dit pas s'il sait s'en servir." : known ? "Il sait s'en servir." : <span className="text-warn">Il ne sait pas s'en servir : il discute seulement.</span>}
          more="Lire un fichier, chercher dans le projet ou lancer une commande passe par des outils que le modèle appelle. S'il ne sait pas le faire, il répond d'après la conversation, sans rien lire ni modifier lui-même."
          below={error && <Note tone="bad">{error}</Note>}
        >
          {told === null && (
            <button className="btn" disabled={trying} title="Pose une courte question à ce modèle" onClick={() => check(server)}>
              {trying ? "Essai en cours…" : known === null ? "Vérifier" : "Vérifier à nouveau"}
            </button>
          )}
        </Row>
      )}
    </>
  );
}
