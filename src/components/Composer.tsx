import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type Bot, type McpServerStatus, type Skill } from "../api";
import { appendQuote, listOf } from "../appHelpers";
import { atMessageStart, connectorItems, insertAt, sendsAsTyped, slashItems, triggerAt, type Command, type Sigil, type Trigger } from "../composerMenu";
import { isWritten, mentionChoices, type MentionChoice } from "../mentions";
import { useSpeaker, whenQueuedLeaves } from "../speaker";
import { ArrowUp, Cross, Paperclip, Stop } from "./icons";
import { FileOrFolder, MENTION_MENU, MentionMenu, mentionOption } from "./MentionMenu";
import { rem } from "../resize";

interface Props {
  sessionId: string;
  /** Le projet, dont « @ » propose les connecteurs MCP. */
  projectId?: string;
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

const COMMANDS: Command[] = [
  { name: "/compact", hint: "Résumer le contexte maintenant pour libérer de la place", arg: false },
  { name: "/plan", hint: "Planifier la tâche, puis l'exécuter étape par étape avec des sous-agents", arg: true },
];

/** Proposée avec les commandes, mais envoyée comme un message : c'est le modèle qui fait le travail. */
const INIT: Command = { name: "/init", hint: "Explorer le projet, puis écrire ou compléter son fichier d'instructions", arg: true };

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
  projectId,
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
  /** Le menu ouvert par « / » ou « @ » sous le curseur, n'importe où dans le texte. */
  const [menu, setMenu] = useState<Trigger | null>(null);
  const [found, setFound] = useState<{ query: string; paths: string[] }>({ query: "", paths: [] });
  /** Connecteurs MCP du projet, relus à chaque ouverture du menu « @ » : leur état change souvent. */
  const [connectors, setConnectors] = useState<McpServerStatus[]>([]);
  const [selected, setSelected] = useState(0);
  /**
   * Curseur à placer dès que le texte imposé (choix dans un menu, brouillon) est écrit, avant toute
   * nouvelle frappe : une image plus tard, une touche tapée vite partirait au bout du texte. Un objet neuf
   * à chaque fois : le texte, lui, peut ne pas changer.
   */
  const [caretAfter, setCaretAfter] = useState<{ at: number } | null>(null);
  /** Dernier texte et curseur lus par `follow`. */
  const followed = useRef({ value: "", caret: 0 });
  const [dragging, setDragging] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);
  const mention = menu?.sigil === "@" ? menu : null;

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
    setCaretAfter({ at: draft.text.length });
  }, [draft?.nonce]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!caretAfter || !el) return;
    el.focus();
    el.setSelectionRange(caretAfter.at, caretAfter.at);
  }, [caretAfter]);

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

  const commands = localCommands && !chat ? COMMANDS : [];
  /** « / » : commandes et skills, avec le modèle local ; « @ » : bots et fichiers, et connecteurs avec le modèle local. */
  const sigils: Sigil[] = chat ? [] : localCommands ? ["/", "@"] : ["@"];

  /** Ce que propose « @ » : les bots, les connecteurs, puis les fichiers trouvés. */
  const cited = mention ? mentionChoices(mention.query, members, others) : [];
  const plugged = mention && localCommands ? connectorItems(mention.query, connectors) : [];
  // En attendant la réponse, seulement ceux d'avant qui conviennent encore : Entrée joindrait un autre fichier.
  const files = !mention || !mention.query.startsWith(found.query)
    ? []
    : mention.query === found.query
      ? found.paths
      : found.paths.filter((p) => p.toLowerCase().includes(mention.query.toLowerCase()));
  const options = cited.length + plugged.length + files.length;
  // Après « / » : les commandes de Willy, en tête du message, puis les skills, cités n'importe où (le
  // message part alors avec leurs instructions).
  const slash = menu?.sigil === "/" ? slashItems(menu.query, atMessageStart(text, menu), [...commands, INIT], skills) : [];
  const active = Math.min(selected, Math.max(slash.length - 1, 0));

  // Après « @ » : les connecteurs, relus à l'ouverture du menu.
  const mentioning = !!mention;
  useEffect(() => {
    if (!mentioning || !localCommands || !projectId) return;
    let cancelled = false;
    api.mcpStatus(projectId, false).then(
      (o) => !cancelled && setConnectors(o.servers),
      () => !cancelled && setConnectors([]),
    );
    return () => {
      cancelled = true;
    };
  }, [mentioning, projectId, localCommands]);

  // Autocomplétion @ : recherche dans les fichiers du projet.
  useEffect(() => {
    if (!mention) return;
    let cancelled = false;
    const t = setTimeout(() => {
      api.searchFiles(sessionId, mention.query).then(
        (paths) => {
          if (cancelled) return;
          setFound({ query: mention.query, paths });
          setSelected((s) => Math.min(s, Math.max(0, cited.length + plugged.length + paths.length - 1)));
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

  /**
   * Le curseur a bougé (frappe, flèches, clic) : le menu suit le mot qu'il touche. Sans mouvement (un
   * `select` en retard, après Échap), rien ne change : le menu fermé le reste.
   */
  function follow(value: string, caret: number) {
    if (followed.current.value === value && followed.current.caret === caret) return;
    followed.current = { value, caret };
    const t = triggerAt(value, caret, sigils);
    if (t?.sigil !== menu?.sigil || t?.start !== menu?.start) setSelected(0);
    setMenu(t);
  }

  function onChange(value: string, caret: number) {
    setText(value);
    follow(value, caret);
  }

  /** Remplace le mot tapé sous le curseur par `value` (vide : il disparaît), et pose le curseur juste après. */
  function complete(t: Trigger, value: string) {
    const r = insertAt(text, t, value);
    setText(r.text);
    setMenu(null);
    followed.current = { value: r.text, caret: r.caret };
    setCaretAfter({ at: r.caret });
  }

  /** Cite un bot ; absent, il est d'abord invité. */
  async function pickBot(t: Trigger, { name, bot, absent }: MentionChoice) {
    if (absent && bot && !(await onInvite?.(bot.id))) return;
    complete(t, `@${name}`);
  }

  /** Le choix numéro `i` du menu « @ » : les bots, les connecteurs, puis les fichiers. */
  function pick(i: number) {
    if (!mention) return;
    if (i < cited.length) return void pickBot(mention, cited[i]);
    if (i < cited.length + plugged.length) return complete(mention, plugged[i - cited.length].insert);
    complete(mention, "");
    addAttachments([files[i - cited.length - plugged.length]]);
  }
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
      setMenu(null);
      return;
    }
    onSend(t, attachments);
    setText("");
    setAttachments([]);
    setMenu(null);
  }

  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (menu?.sigil === "/" && slash.length > 0 && !e.nativeEvent.isComposing) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setSelected((active + (e.key === "ArrowDown" ? 1 : slash.length - 1)) % slash.length);
        return;
      }
      // Une commande sans suite déjà tapée en entier (« /compact ») : Entrée l'envoie.
      if ((e.key === "Enter" && !e.shiftKey && !sendsAsTyped(slash[active], menu, commands)) || e.key === "Tab") {
        e.preventDefault();
        complete(menu, slash[active].insert);
        return;
      }
    }
    if (mention && options > 0 && !e.nativeEvent.isComposing) {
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
    if (e.key === "Escape" && menu) {
      e.preventDefault();
      setMenu(null);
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
        {menu?.sigil === "/" && slash.length > 0 && (
          <div role="listbox" aria-label="Commandes et skills" className="menu over-composer inset-x-0 max-h-72 overflow-auto">
            {slash.map((item, i) => (
              <button
                key={item.kind + item.label}
                role="option"
                aria-selected={i === active}
                className={`w-full flex items-center gap-3 px-3 h-8 rounded-sm text-left text-xs ${i === active ? "bg-hover text-fg" : "text-muted"}`}
                onMouseEnter={() => setSelected(i)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  complete(menu, item.insert);
                }}
              >
                <span className="font-mono text-fg shrink-0">{item.label}</span>
                <span className="truncate">{item.hint}</span>
              </button>
            ))}
          </div>
        )}
        {mention && options > 0 && (
          <MentionMenu bots={cited} connectors={plugged} files={files} selected={selected} onSelect={setSelected} onPick={pick} />
        )}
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
              ? `${speaker.name} travaille… Entrée met ton message en attente, ${waiting.length ? `il partira avant ${listOf(waiting)}` : whenQueuedLeaves(speaker)}`
              : room
                ? `Parle à tes bots de ${room}, @ pour en citer un`
              : chat
                ? `Demande quelque chose à ${speaker.name}… (↑ pour modifier)`
                : `Demande quelque chose à ${speaker.name}… (${[localCommands ? "@ pour un bot, un connecteur ou un fichier" : "@ pour un bot ou un fichier", ...(localCommands ? ["/ pour les commandes et les skills"] : []), ...(onEditLast ? ["↑ pour modifier"] : [])].join(", ")})`)
          }
          onChange={(e) => onChange(e.target.value, e.target.selectionStart)}
          onSelect={(e) => follow(e.currentTarget.value, e.currentTarget.selectionStart)}
          onKeyDown={onKeyDown}
          onBlur={() => setTimeout(() => setMenu(null), 120)}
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
