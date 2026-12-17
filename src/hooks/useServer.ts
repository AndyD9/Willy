import { useCallback, useEffect, useRef, useState } from "react";
import { follow } from "../backend";
import { api, serverOf, type Provider, type ServerInfo, type Settings } from "../api";
import { hostOf } from "../appHelpers";
import { patched, type Patch } from "../patch";

/** État du serveur de modèles principal, affiché dans la barre latérale et l'accueil. */
export interface ServerStatus {
  ok: boolean;
  /** Moteur annoncé par le serveur (llama.cpp, Ollama…), sinon son hôte. */
  name: string;
  /** Hôte et port (localhost:8080). */
  address: string;
  /** Adresse complète de l'API. */
  url: string;
  provider: Provider;
  contextWindow: number;
  slots: number;
  /** Vérification en cours. */
  checking: boolean;
}

export type Server = ReturnType<typeof useServer>;

/** Réglages, et état du serveur de l'agent principal (modèles, infos, vérifications régulières). */
export function useServer() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [models, setModels] = useState<string[]>([]);
  const [serverInfo, setServerInfo] = useState<ServerInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const settingsRef = useRef(settings);
  /** Dernière écriture : les suivantes attendent leur tour, pour que la plus récente gagne. */
  const saving = useRef<Promise<unknown>>(Promise.resolve());
  settingsRef.current = settings;

  /** Applique des réglages tout de suite, puis les écrit, chacun à son tour. */
  const write = useCallback(async (s: Settings) => {
    settingsRef.current = s;
    setSettings(s);
    const done = saving.current.catch(() => {}).then(() => api.saveSettings(s));
    saving.current = done;
    await done;
  }, []);

  /** Numéro de la dernière vérification : la réponse d'une plus ancienne, sur un autre serveur, ne compte plus. */
  const checks = useRef(0);

  /** Interroge le serveur de l'agent principal ; choisit un modèle s'il n'y en a pas encore. */
  const checkServer = useCallback(async () => {
    const asked = settingsRef.current;
    if (!asked) return;
    const turn = ++checks.current;
    const last = () => turn === checks.current;
    setChecking(true);
    try {
      const m = await api.listModels(serverOf(asked, "main"));
      if (!last()) return;
      setModels(m);
      // Les réglages du moment : ils ont pu changer pendant que le serveur répondait.
      let s = settingsRef.current ?? asked;
      if (!s.roles.main.model && m.length) {
        s = { ...s, roles: { ...s.roles, main: { ...s.roles.main, model: m[0] } } };
        await write(s);
      }
      api.serverInfo(serverOf(s, "main"), s.roles.main.model).then(
        (info) => last() && setServerInfo(info),
        () => last() && setServerInfo(null),
      );
    } catch {
      if (last()) setModels([]);
    } finally {
      if (last()) setChecking(false);
    }
  }, []);

  // Willy a repris des valeurs sur le serveur avant un tour (contexte, slots) : on relit les réglages.
  useEffect(() => {
    return follow("settings", async () => {
      // Après nos propres écritures : sinon on relirait les réglages d'avant.
      await saving.current.catch(() => {});
      setSettings(await api.getSettings());
    });
  }, []);

  // Serveur injoignable : nouvel essai toutes les 15 s, et au retour sur la fenêtre.
  // Joignable : vérification chaque minute, pour voir s'il tombe.
  const serverOk = models.length > 0;
  const serverOkRef = useRef(serverOk);
  serverOkRef.current = serverOk;
  useEffect(() => {
    const id = setInterval(() => checkServer(), serverOk ? 60000 : 15000);
    return () => clearInterval(id);
  }, [serverOk, checkServer]);

  // Retour sur la fenêtre : on revérifie le serveur s'il était tombé.
  useEffect(() => {
    const onFocus = () => {
      if (!serverOkRef.current) checkServer();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [checkServer]);

  /** Chargement initial : les réglages. Le serveur est interrogé ensuite, sans faire attendre : il peut être éteint. */
  async function loadSettings() {
    const s = await api.getSettings();
    settingsRef.current = s;
    setSettings(s);
    void checkServer();
  }

  /** Enregistre des réglages ; le serveur principal est revérifié s'il change. */
  async function saveSettings(s: Settings) {
    const before = settingsRef.current;
    await write(s);
    const main = (x: Settings) => JSON.stringify([serverOf(x, "main"), x.roles.main.model]);
    if (!before || main(before) !== main(s)) checkServer();
  }

  async function updateSettings(patch: Patch<Settings>) {
    if (settingsRef.current) await saveSettings(patched(settingsRef.current, patch));
  }

  const mainServer = settings && serverOf(settings, "main");
  const status: ServerStatus | null = mainServer && {
    ok: serverOk,
    checking,
    name: serverInfo?.kind ?? (mainServer.provider === "ollama" ? "Ollama" : hostOf(mainServer.base_url)),
    address: hostOf(mainServer.base_url),
    url: mainServer.base_url,
    provider: mainServer.provider,
    contextWindow: serverInfo?.context_window ?? mainServer.context_window,
    slots: serverInfo?.slots ?? mainServer.slots,
  };

  return {
    settings,
    setSettings,
    models,
    checking,
    serverOk,
    status,
    checkServer,
    loadSettings,
    saveSettings,
    updateSettings,
  };
}
