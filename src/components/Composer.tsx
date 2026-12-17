import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type Bot, type Skill } from "../api";
import { appendQuote, listOf } from "../appHelpers";
import { isWritten, mentionChoices, type MentionChoice } from "../mentions";
import { useSpeaker } from "../speaker";
import { ArrowUp, Cross, Paperclip, Stop } from "./icons";
import { FileOrFolder, MENTION_MENU, MentionMenu, mentionOption } from "./MentionMenu";
import { rem } from "../resize";

interface Props {
  sessionId: string;
  projectPath: string;
  running: boolean;
  disabled?: string | null;
  onSend: (text: string, attachments: string[]) => void;
  onStop: () => void;
  onCommand: (command: string) => void;
  /** Les commandes de Willy (/compact, /plan) n'existent qu'avec le modèle local. */
  localCommands?: boolean;
  /** Skills du projet, proposés après « / » (modèle local). */
  skills?: Skill[];
  /**
   * Conversation de l'Assistant : pas de projet, donc ni « @ » pour joindre un fichier du projet,
   * ni commandes, ni skills.
   */
  chat?: boolean;
  /** Dans le salon : le nom du projet dont on parle. */
  room?: string;
  /** Les bots présents, puis ceux qu'on peut inviter : « @ » les cite. */
  members?: Bot[];
  others?: Bot[];
  /** Fait entrer un bot dans la conversation ; faux si on y renonce. */
  onInvite?: (bot: string) => Promise<boolean>;
  /** Noms des bots qui attendent leur tour : un message passe devant eux. */
  waiting?: string[];
  /** ↑ dans le champ vide : reprendre le dernier message pour le modifier. */
  onEditLast?: () => void;
  /** Texte à charger dans le champ (modification d'un message) ; `nonce` force le rechargement. */
  draft?: { text: string; attachments: string[]; nonce: number } | null;
  /** Passage d'une réponse à citer à la suite du texte déjà saisi ; `nonce` distingue deux citations. */
  quote?: { text: string; nonce: number } | null;
  /** Un message est en cours de modification : Échap l'abandonne. */
  editing?: boolean;
  onCancelEdit?: () => void;
  /** La carte est en haut de l'écran (session vide) : ses menus s'ouvrent vers le bas. */
  below?: boolean;
  footer: ReactNode;
}

const COMMANDS = [
  { name: "/compact", hint: "Résumer le contexte maintenant pour libérer de la place", arg: false },
  { name: "/plan", hint: "Planifier la tâche, puis l'exécuter étape par étape avec des sous-agents", arg: true },
];

/** Proposée avec les commandes, mais envoyée comme un message : c'est le modèle qui fait le travail. */
const INIT = { name: "/init", hint: "Explorer le projet, puis écrire ou compléter son fichier d'instructions", arg: true };

/** Chemin relatif au projet si possible. */
function relative(projectPath: string, p: string) {
  const root = projectPath.endsWith("/") ? projectPath : projectPath + "/";
  return p.startsWith(root) ? p.slice(root.length) : p;
}

/**
 * Ce qui n'est pas encore parti, par session : changer de session, ou passer par le terminal d'un agent,
 * démonte la zone de saisie.
 */
const drafts = new Map<string, { text: string; attachments: string[] }>();
/** Dernier texte imposé par l'application déjà mis dans le champ : il ne revient pas à la réouverture. */
let filled = 0;

/** Toujours le même tableau vide : pas de nouveau calcul à chaque rendu. */
const NONE: Bot[] = [];

export function Composer({
  sessionId,
  projectPath,
  running,
  disabled,
  onSend,
  onStop,
  onCommand,
  localCommands = true,
  skills = [],
  chat = false,
  room,
  members = NONE,
  others = NONE,
  onInvite,
  waiting = [],
  onEditLast,
  draft,
  quote,
  editing,
  onCancelEdit,
  below,
  footer,
}: Props) {
  const [text, setText] = useState(() => drafts.get(sessionId)?.text ?? "");
  const [attachments, setAttachments] = useState<string[]>(() => drafts.get(sessionId)?.attachments ?? []);
  const [mention, setMention] = useState<{ query: string; start: number } | null>(null);
  const [found, setFound] = useState<{ query: string; paths: string[] }>({ query: "", paths: [] });
  const [selected, setSelected] = useState(0);
  const [dragging, setDragging] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);

  // Un message en cours de modification n'est pas un brouillon : y renoncer rend ce qui s'écrivait avant.
  useEffect(() => {
    if (editing) return;
    if (text || attachments.length) drafts.set(sessionId, { text, attachments });
    else drafts.delete(sessionId);
  }, [sessionId, text, attachments, editing]);

  // Brouillon imposé par l'application (modification du dernier message).
  useEffect(() => {
    if (!draft || draft.nonce === filled) return;
    filled = draft.nonce;
    setText(draft.text);
    setAttachments(draft.attachments);
    const el = ref.current;
    if (el) {
      el.focus();
      requestAnimationFrame(() => el.setSelectionRange(draft.text.length, draft.text.length));
    }
  }, [draft?.nonce]);

  // Citation demandée depuis le fil. Celle déjà là à l'ouverture de la session a été traitée ailleurs.
  const quoted = useRef(quote?.nonce);
  useEffect(() => {
    if (!quote || quote.nonce === quoted.current) return;
    quoted.current = quote.nonce;
    setText((cur) => appendQuote(cur, quote.text));
    const el = ref.current;
    if (el) {
      el.focus();
      requestAnimationFrame(() => {
        el.setSelectionRange(el.value.length, el.value.length);
        el.scrollTop = el.scrollHeight;
      });
    }
  }, [quote?.nonce]);

  // Hauteur automatique du champ : elle suit le texte, et la largeur (canevas ouvert, fenêtre réduite).
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const fit = () => {
      el.style.height = "auto";
      el.style.height = Math.min(el.scrollHeight, 16 * rem()) + "px";
    };
    let width = el.clientWidth;
    const resized = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      fit();
    });
    fit();
    resized.observe(el);
    return () => resized.disconnect();
  }, [text]);

  /** Ce que propose « @ » : les bots, puis les fichiers trouvés. */
  const cited = mention && !chat ? mentionChoices(mention.query, members, others) : [];
  // En attendant la réponse, seulement ceux d'avant qui conviennent encore : Entrée joindrait un autre fichier.
  const files = !mention || !mention.query.startsWith(found.query)
    ? []
    : mention.query === found.query
      ? found.paths
      : found.paths.filter((p) => p.toLowerCase().includes(mention.query.toLowerCase()));
  const options = cited.length + files.length;

  // Autocomplétion @ : recherche dans les fichiers du projet.
  useEffect(() => {
    if (!mention) return;
    let cancelled = false;
    const t = setTimeout(() => {
      api.searchFiles(sessionId, mention.query).then(
        (paths) => {
          if (cancelled) return;
          setFound({ query: mention.query, paths });
          setSelected((s) => Math.min(s, Math.max(0, cited.length + paths.length - 1)));
        },
        () => !cancelled && setFound({ query: mention.query, paths: [] }),
      );
    }, 90);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [mention?.query, sessionId]);

  // Glisser-déposer de fichiers depuis le Finder.
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") setDragging(true);
      else if (p.type === "leave") setDragging(false);
      else if (p.type === "drop") {
        setDragging(false);
        addAttachments(p.paths.map((x) => relative(projectPath, x)));
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [projectPath]);

  function addAttachments(paths: string[]) {
    setAttachments((cur) => [...cur, ...paths.filter((p) => !cur.includes(p))]);
    ref.current?.focus();
  }

  function onChange(value: string, caret: number) {
    setText(value);
    const m = /(^|\s)@([^\s@]*)$/.exec(value.slice(0, caret));
    if (m && !chat) {
      setMention({ query: m[2], start: caret - m[2].length - 1 });
      setSelected(0);
    } else setMention(null);
  }

  /** Remplace le « @… » en cours par `by`, et pose le curseur après. */
  function complete(by: string) {
    const el = ref.current;
    if (!mention || !el) return;
    const { start, query } = mention;
    setText((cur) => {
      const rest = cur.slice(start + 1 + query.length);
      // `by` apporte déjà son espace.
      return cur.slice(0, start) + by + (by && rest.startsWith(" ") ? rest.slice(1) : rest);
    });
    setMention(null);
    el.focus();
    requestAnimationFrame(() => el.setSelectionRange(start + by.length, start + by.length));
  }

  function pickFile(path: string) {
    complete("");
    addAttachments([path]);
  }

  /** Cite un bot ; absent, il est d'abord invité. */
  async function pickBot({ name, bot, absent }: MentionChoice) {
    if (absent && bot && !(await onInvite?.(bot.id))) return;
    complete(`@${name} `);
  }

  /** Le choix numéro `i` du menu : les bots, puis les fichiers. */
  const pick = (i: number) => (i < cited.length ? void pickBot(cited[i]) : pickFile(files[i - cited.length]));

  const commands = localCommands && !chat ? COMMANDS : [];
  /** Un message part avec du texte, ou avec des pièces jointes seules. */
  const canSend = !disabled && (!!text.trim() || attachments.length > 0);
  const speaker = useSpeaker();

  function send() {
    const t = text.trim();
    if (!canSend) return;
    const cmd = commands.find((c) => (c.arg ? t.startsWith(c.name + " ") : t === c.name));
    if (cmd) {
      // Les commandes ne se mettent pas en file : elles attendent la fin du tour.
      if (running) return;
      onCommand(t);
      setText("");
      return;
    }
    onSend(t, attachments);
    setText("");
    setAttachments([]);
    setMention(null);
  }

  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (mention && options > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelected((s) => (s + 1) % options);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelected((s) => (s - 1 + options) % options);
        return;
      }
      // Le nom d'un bot présent est déjà écrit en entier : Entrée envoie.
      const written = e.key === "Enter" && isWritten(cited[selected], mention.query);
      if ((e.key === "Enter" && !written) || e.key === "Tab") {
        e.preventDefault();
        pick(selected);
        return;
      }
    }
    if (e.key === "Escape" && mention) {
      e.preventDefault();
      setMention(null);
      return;
    }
    if (e.key === "Escape" && editing) {
      e.preventDefault();
      setText(drafts.get(sessionId)?.text ?? "");
      setAttachments(drafts.get(sessionId)?.attachments ?? []);
      onCancelEdit?.();
      return;
    }
    if (e.key === "ArrowUp" && !text && attachments.length === 0 && !running && onEditLast) {
      e.preventDefault();
      onEditLast();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      send();
    }
  }

  async function attachFiles() {
    const picked = await open({ multiple: true, defaultPath: projectPath });
    if (!picked) return;
    const list = Array.isArray(picked) ? picked : [picked];
    addAttachments(list.map((p) => relative(projectPath, p)));
  }

  // Après « / » : les commandes de Willy, puis les skills (le message part alors avec leurs instructions).
  const slash = localCommands && !chat
    ? [...COMMANDS, INIT, ...skills.filter((s) => `/${s.name}` !== INIT.name).map((s) => ({ name: `/${s.name}`, hint: s.description, arg: true }))]
    : [];
  const commandHints = text.startsWith("/") && !text.includes(" ") ? slash.filter((c) => c.name.startsWith(text)).slice(0, 8) : [];

  // Une carte dans la colonne de lecture (pr-3 : la piste de défilement réservée du fil). Ses
  // contrôles, arrondis `md`, sont à 8 px de son bord : arrondi `xl`.
  return (
    <div className="pr-3">
    <div className="relative max-w-3xl mx-auto px-6 pb-6">
      <div
        data-menus={below ? "below" : undefined}
        className={`relative @container rounded-xl frame p-2 transition-colors ${
          dragging ? "frame-faint bg-hover" : "frame-line-strong bg-bg focus-within:frame-faint"
        }`}
      >
        {/* Les menus s'ouvrent au-dessus de la carte, à sa largeur (en dessous, dans une session vide). */}
        {commandHints.length > 0 && (
          <div className="menu over-composer inset-x-0">
            {commandHints.map((c) => (
              <button
                key={c.name}
                className="w-full flex items-center gap-3 px-3 h-8 rounded-sm text-left text-xs hover:bg-hover"
                onMouseDown={(e) => {
                  e.preventDefault();
                  setText(c.arg ? c.name + " " : c.name);
                }}
              >
                <span className="font-mono text-fg shrink-0">{c.name}</span>
                <span className="text-muted truncate">{c.hint}</span>
              </button>
            ))}
          </div>
        )}
        {mention && options > 0 && <MentionMenu bots={cited} files={files} selected={selected} onSelect={setSelected} onPick={pick} />}
        {attachments.length > 0 && (
          <div className="flex flex-wrap gap-2 px-2 pt-1">
            {attachments.map((p) => (
              <span
                key={p}
                className="inline-flex items-center gap-1 h-6 rounded-sm text-xs font-mono text-fg bg-raised pl-2 pr-1"
              >
                <FileOrFolder path={p} className="size-3" />
                <span className="max-w-64 truncate">{p}</span>
                <button
                  className="size-4 inline-flex items-center justify-center rounded-sm text-faint hover:text-fg hover:bg-hover"
                  title="Retirer"
                  aria-label={`Retirer ${p}`}
                  onClick={() => setAttachments(attachments.filter((x) => x !== p))}
                >
                  <Cross className="size-3" />
                </button>
              </span>
            ))}
          </div>
        )}
        <textarea
          ref={ref}
          rows={1}
          value={text}
          data-composer
          placeholder={
            disabled ??
            (running
              ? `${speaker.name} travaille… Entrée met ton message en file, il partira ${waiting.length ? `avant ${listOf(waiting)}` : "à la fin du tour"}`
              : room
                ? `Parle à tes bots de ${room}, @ pour en citer un`
              : chat
                ? `Demande quelque chose à ${speaker.name}… (↑ pour modifier)`
                : `Demande quelque chose à ${speaker.name}… (${["@ pour un bot ou un fichier", ...(localCommands ? ["/ pour les commandes et les skills"] : []), ...(onEditLast ? ["↑ pour modifier"] : [])].join(", ")})`)
          }
          onChange={(e) => onChange(e.target.value, e.target.selectionStart)}
          onKeyDown={onKeyDown}
          onBlur={() => setTimeout(() => setMention(null), 120)}
          aria-label={`Message à ${speaker.name}`}
          aria-autocomplete={chat ? undefined : "list"}
          aria-controls={mention && options > 0 ? MENTION_MENU : undefined}
          aria-activedescendant={mention && options > 0 ? mentionOption(selected) : undefined}
          className="block w-full min-h-14 resize-none bg-transparent outline-none px-2 py-2 text-sm placeholder:text-faint"
        />
        {/* Pied : joindre, qui répond, mode, contexte, puis l'envoi à droite. Étroit (canevas ouvert), le
            bot et le mode passent sur leur propre ligne, au-dessus. */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <button title="Joindre des fichiers" aria-label="Joindre des fichiers" className="btn-icon size-10 rounded-md" onClick={attachFiles}>
            <Paperclip />
          </button>
          <div className="order-first basis-full @md:order-none @md:basis-0 grow min-w-0 flex flex-wrap @2xl:flex-nowrap items-center gap-2">{footer}</div>
          {running ? (
            <button title="Interrompre (Échap)" aria-label="Interrompre" className="btn btn-on size-10 px-0" onClick={onStop}>
              <Stop />
            </button>
          ) : (
            <button
              title="Envoyer (Entrée)"
              aria-label="Envoyer"
              disabled={!canSend}
              className="btn btn-primary size-10 px-0 disabled:opacity-100 disabled:bg-raised disabled:border-raised disabled:text-faint"
              onClick={send}
            >
              <ArrowUp />
            </button>
          )}
        </div>
      </div>
    </div>
    </div>
  );
}
