import { useMemo, useRef, useState, type ComponentProps } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCitable } from "../../speaker";
import { Check, Copy } from "../icons";
import { citeBots } from "./citeBots";

async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
}

/** Bouton « copier » qui confirme d'une coche. */
export function CopyButton({ get, className, label }: { get: () => string; className?: string; label?: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      title="Copier"
      aria-label={label ? undefined : "Copier"}
      className={`flex items-center gap-1 h-6 px-1 rounded-sm text-xs text-faint hover:text-fg hover:bg-hover ${className ?? ""}`}
      onClick={() => {
        copyText(get());
        setDone(true);
        setTimeout(() => setDone(false), 1200);
      }}
    >
      {done ? <Check className="text-ok" /> : <Copy />}
      {label && (done ? "Copié" : label)}
    </button>
  );
}

/** Bloc de code Markdown, avec un bouton pour le copier. */
function CodeBlock({ children, node: _node, ...rest }: ComponentProps<"pre"> & { node?: unknown }) {
  const ref = useRef<HTMLPreElement>(null);
  return (
    <div className="relative group/code">
      <pre ref={ref} {...rest}>
        {children}
      </pre>
      <CopyButton
        get={() => ref.current?.innerText ?? ""}
        className="absolute top-2 right-2 bg-raised opacity-0 group-hover/code:opacity-100 focus-visible:opacity-100"
      />
    </div>
  );
}

/**
 * Lien Markdown : une adresse web s'ouvre dans le navigateur de l'utilisateur ; aucun lien ne
 * remplace la page de Willy (un clic sur un chemin relatif la vidait).
 */
function Link({ href, children, node: _node, ...rest }: ComponentProps<"a"> & { node?: unknown }) {
  const external = !!href && /^(https?|mailto):/i.test(href);
  return (
    <a
      {...rest}
      href={href}
      title={external ? href : undefined}
      onClick={(e) => {
        e.preventDefault();
        if (external) openUrl(href).catch(() => {});
      }}
    >
      {children}
    </a>
  );
}

/** Tableau Markdown, dans un cadre qui défile quand il est trop large. */
function Table({ children, node: _node, ...rest }: ComponentProps<"table"> & { node?: unknown }) {
  return (
    <div className="table-frame">
      <table {...rest}>{children}</table>
    </div>
  );
}

const MD_COMPONENTS = { pre: CodeBlock, a: Link, table: Table };

export function Markdown({ text }: { text: string }) {
  const bots = useCitable();
  const plugins = useMemo(() => (bots.length ? [citeBots(bots)] : []), [bots]);
  return (
    <ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={plugins} components={MD_COMPONENTS}>
      {text}
    </ReactMarkdown>
  );
}
