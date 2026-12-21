import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type McpServerStatus, type Skill } from "../api";
import { appendQuote } from "../appHelpers";
import {
  atMessageStart,
  connectorItems,
  fileItems,
  insertAt,
  sendsAsTyped,
  slashItems,
  triggerAt,
  type Command,
  type MenuItem,
  type Sigil,
  type Trigger,
} from "../composerMenu";
import { ArrowUp, Cross, FileIcon, Folder, Paperclip, Stop } from "./icons";
import { useSpeaker, whenQueuedLeaves } from "../speaker";
import { rem } from "../resize";

interface Props {
  sessionId: string;
  projectId: string;
  projectPath: string;
  running: boolean;
  disabled?: string | null;
  onSend: (text: string, attachments: string[]) => void;
  onStop: () => void;
  onCommand: (command: string) => void;
  /** Les commandes de Willy (/compact, /plan) n'existent qu'avec le modèle local. */
  localCommands?: boolean;
  /** Skills du projet, proposés après « / » (modèle local), à n'importe quelle place du texte. */
  skills?: Skill[];
  /**
   * Conversation de l'Assistant : pas de projet, donc ni « @ » pour joindre un fichier du projet ou
   * citer un connecteur, ni commandes, ni skills.
   */
  chat?: boolean;
  /** ↑ dans le champ vide : reprendre le dernier message pour le modifier. */
  onEditLast?: () => void;
  /** Texte à charger dans le champ (modification d'un message) ; `nonce` force le rechargement. */
  draft?: { text: string; attachments: string[]; nonce: number } | null;
  /** Passage d'une réponse à citer à la suite du texte déjà saisi ; `nonce` distingue deux citations. */
  quote?: { text: string; nonce: number } | null;
  /** Un message est en cours de modification : Échap l'abandonne. */
  editing?: boolean;
  onCancelEdit?: () => void;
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
  onEditLast,
  draft,
  quote,
  editing,
  onCancelEdit,
  footer,
}: Props) {
  const [text, setText] = useState("");
  const [attachments, setAttachments] = useState<string[]>([]);
  /** Le menu ouvert par « / » ou « @ » sous le curseur. */
  const [menu, setMenu] = useState<Trigger | null>(null);
  /** Fichiers du projet trouvés pour la saisie après « @ ». */
  const [files, setFiles] = useState<string[]>([]);
  /** Connecteurs MCP du projet, relus à chaque ouverture du menu « @ » : leur état change souvent. */
  const [connectors, setConnectors] = useState<McpServerStatus[]>([]);
  const [selected, setSelected] = useState(0);
  /**
   * Curseur à placer dès que le texte imposé (choix dans le menu, brouillon) est écrit, avant toute
   * nouvelle frappe : une image plus tard, une touche tapée vite partirait au bout du texte. Un objet neuf
   * à chaque fois : le texte, lui, peut ne pas changer (« @figma » tapé en entier devant une espace).
   */
  const [caretAfter, setCaretAfter] = useState<{ at: number } | null>(null);
  /** Dernier texte et curseur lus par `follow`. */
  const followed = useRef({ value: "", caret: 0 });
  const [dragging, setDragging] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);

  // Brouillon imposé par l'application (modification du dernier message).
  useEffect(() => {
    if (!draft) return;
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
  /** « / » : commandes et skills, avec le modèle local ; « @ » : fichiers, et connecteurs avec le modèle local. */
  const sigils: Sigil[] = chat ? [] : localCommands ? ["/", "@"] : ["@"];
  const mentioning = menu?.sigil === "@";

  // Après « @ » : les connecteurs, relus à l'ouverture du menu.
  useEffect(() => {
    if (!mentioning || !localCommands) return;
    let cancelled = false;
    api.mcpStatus(projectId, false).then(
      (o) => !cancelled && setConnectors(o.servers),
      () => !cancelled && setConnectors([]),
    );
    return () => {
      cancelled = true;
    };
  }, [mentioning, projectId, localCommands]);

  // Après « @ » : recherche dans les fichiers du projet.
  useEffect(() => {
    if (!mentioning) return;
    let cancelled = false;
    const t = setTimeout(() => {
      api.searchFiles(sessionId, menu.query).then((r) => {
        if (!cancelled) setFiles(r);
      });
    }, 90);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [mentioning, menu?.query, sessionId]);

  // Après « / » : les commandes de Willy, en tête du message, puis les skills (le message part alors
  // avec leurs instructions).
  const items: MenuItem[] = !menu
    ? []
    : menu.sigil === "/"
      ? slashItems(menu.query, atMessageStart(text, menu), [...commands, INIT], skills)
      : [...connectorItems(menu.query, localCommands ? connectors : []), ...fileItems(files)];
  const active = Math.min(selected, Math.max(items.length - 1, 0));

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
    if (t?.sigil !== "@") setFiles([]);
    setMenu(t);
  }

  function onChange(value: string, caret: number) {
    setText(value);
    follow(value, caret);
  }

  /** Met l'élément choisi à la place du mot tapé, curseur juste après ; un fichier part en pièce jointe. */
  function pick(item: MenuItem) {
    if (!menu) return;
    const r = insertAt(text, menu, item.insert);
    setText(r.text);
    setMenu(null);
    if (item.kind === "file") addAttachments([item.label]);
    followed.current = { value: r.text, caret: r.caret };
    setCaretAfter({ at: r.caret });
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
    } else {
      onSend(t, attachments);
      setAttachments([]);
    }
    setText("");
    setMenu(null);
  }

  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (menu && items.length > 0 && !e.nativeEvent.isComposing) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelected((active + 1) % items.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelected((active - 1 + items.length) % items.length);
        return;
      }
      if ((e.key === "Enter" && !e.shiftKey && !sendsAsTyped(items[active], menu, commands)) || e.key === "Tab") {
        e.preventDefault();
        pick(items[active]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setMenu(null);
        return;
      }
    }
    if (e.key === "Escape" && editing) {
      e.preventDefault();
      setText("");
      setAttachments([]);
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
  // contrôles, arrondis à 8, sont à 8 px de son bord : arrondi 16.
  return (
    <div className="pr-3">
    <div className="relative max-w-3xl mx-auto px-6 pb-6">
      {menu && items.length > 0 && (
        <div
          role="listbox"
          aria-label={menu.sigil === "/" ? "Commandes et skills" : "Connecteurs et fichiers"}
          className="absolute bottom-full mb-2 left-6 right-6 max-h-72 overflow-auto menu p-1 z-20"
        >
          {items.map((item, i) => (
            <button
              key={item.kind + item.label}
              role="option"
              aria-selected={i === active}
              className={`w-full flex items-center gap-3 px-3 h-8 rounded-sm text-left text-xs ${
                i === active ? "bg-hover text-fg" : "text-muted"
              }`}
              onMouseEnter={() => setSelected(i)}
              onMouseDown={(e) => {
                e.preventDefault();
                pick(item);
              }}
            >
              {item.kind === "file" ? (
                <span className="flex items-center gap-2 min-w-0 font-mono">
                  {item.label.endsWith("/") ? <Folder /> : <FileIcon />}
                  <span className="truncate">{item.label}</span>
                </span>
              ) : (
                <>
                  <span className="font-mono text-fg shrink-0">{item.label}</span>
                  <span className="text-muted truncate">{item.hint}</span>
                </>
              )}
            </button>
          ))}
        </div>
      )}

      <div
        className={`@container rounded-xl frame p-2 transition-colors ${
          dragging ? "frame-faint bg-hover" : "frame-line-strong bg-bg focus-within:frame-faint"
        }`}
      >
        {attachments.length > 0 && (
          <div className="flex flex-wrap gap-2 px-2 pt-1">
            {attachments.map((p) => (
              <span
                key={p}
                className="inline-flex items-center gap-1 h-6 rounded-sm text-xs font-mono text-fg bg-raised pl-2 pr-1"
              >
                {p.endsWith("/") ? <Folder className="size-3" /> : <FileIcon className="size-3" />}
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
              ? `${speaker.name} travaille… Entrée met ton message en attente, ${whenQueuedLeaves(speaker)}`
              : chat
                ? `Demande quelque chose à ${speaker.name}… (↑ pour modifier)`
                : `Demande quelque chose à ${speaker.name}… (${localCommands ? "@ fichiers et connecteurs, / commandes et skills, ↑ pour modifier" : "@ pour joindre"})`)
          }
          onChange={(e) => onChange(e.target.value, e.target.selectionStart)}
          onSelect={(e) => {
            const el = e.currentTarget;
            if (el.selectionStart === el.selectionEnd) follow(el.value, el.selectionStart);
          }}
          onKeyDown={onKeyDown}
          onBlur={() => setTimeout(() => setMenu(null), 120)}
          aria-label={`Message à ${speaker.name}`}
          className="block w-full min-h-14 resize-none bg-transparent outline-none px-2 py-2 text-sm placeholder:text-faint"
        />
        {/* Pied : joindre, moteur, mode, contexte, puis l'envoi à droite. Étroit (canevas ouvert), le
            moteur et le mode passent sur leur propre ligne, au-dessus. */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <button title="Joindre des fichiers" aria-label="Joindre des fichiers" className="btn-icon size-10 rounded-md" onClick={attachFiles}>
            <Paperclip />
          </button>
          <div className="order-first basis-full @md:order-none @md:basis-0 grow min-w-0 flex items-center gap-2">{footer}</div>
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
