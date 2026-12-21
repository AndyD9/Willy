// Les modèles entre lesquels choisir celui d'un bot dans une session : ceux de son agent CLI, ou ceux
// de tous les serveurs pour un bot à modèle. Lus une fois par lancement de l'app : Codex démarre pour
// répondre, et les serveurs en ligne comptent leurs appels.
import { api, type Bot, type Server, type SessionModel, type Settings } from "./api";

/** Des modèles, sous le nom de leur serveur quand ils en ont un. */
export interface ModelGroup {
  label: string | null;
  choices: SessionModel[];
}

const asked = new Map<string, Promise<string[]>>();

/** Une seule demande à la fois par source ; un échec n'est pas retenu, il sera retenté. */
function once(key: string, load: () => Promise<string[]>): Promise<string[]> {
  let found = asked.get(key);
  if (!found) {
    found = load().catch(() => {
      asked.delete(key);
      return [];
    });
    asked.set(key, found);
  }
  return found;
}

/** Ce qu'un serveur propose ; son adresse fait la clé, elle change avec lui. */
const ofServer = (server: Server) => once(`server:${server.id}:${server.base_url}`, () => api.listModels(server));

/** Les modèles qu'on peut donner à ce bot ; vide si son agent ne laisse pas choisir. */
export async function modelGroups(bot: Bot, settings: Settings): Promise<ModelGroup[]> {
  const { engine } = bot;
  if (engine.kind === "cli") {
    const models = await once(`agent:${engine.agent}`, () => api.agentModels(engine.agent));
    return models.length ? [{ label: null, choices: models.map((model) => ({ server: "", model })) }] : [];
  }
  const groups = await Promise.all(
    settings.servers.map(async (server) => ({
      label: settings.servers.length > 1 ? server.name : null,
      choices: (await ofServer(server)).map((model) => ({ server: server.id, model })),
    })),
  );
  return groups.filter((g) => g.choices.length);
}

/** Pour la valeur d'un menu, et retour. */
export const choiceKey = (c: SessionModel) => JSON.stringify([c.server, c.model]);
export function fromChoiceKey(key: string): SessionModel {
  const [server, model] = JSON.parse(key) as [string, string];
  return { server, model };
}
