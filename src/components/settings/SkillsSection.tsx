import { useEffect, useState } from "react";
import { open as pickPath } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type Skill, type SkillsOverview } from "../../api";
import { HOME_DIR } from "../../appId";
import { useConfirm } from "../Confirm";
import { Chevron, Eye, Folder, Plus, Trash } from "../icons";
import { field, label, ScopeToggle, SectionTitle } from "./fields";

/**
 * Skills du projet actif et skills communs : en créer, en importer, les ouvrir pour les écrire,
 * les supprimer. `onChange` prévient l'application que la liste a changé (suggestions après « / »).
 */
export function SkillsSection({ projectId, onChange }: { projectId: string | null; onChange: () => void }) {
  const [data, setData] = useState<SkillsOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  /** Rangement d'un nouveau skill : tous les projets, ou le dossier de celui-ci. */
  const [global, setGlobal] = useState(true);
  const [draft, setDraft] = useState<{ name: string; description: string } | null>(null);
  const [confirm, confirmNode] = useConfirm();

  async function load() {
    try {
      setData(await api.skillsList(projectId));
    } catch (e) {
      setError(String(e));
    }
  }

  useEffect(() => {
    load();
  }, [projectId]);

  /** Lance une action, puis relit la liste. */
  async function run(action: () => Promise<unknown>) {
    setError(null);
    try {
      await action();
      await load();
      onChange();
    } catch (e) {
      setError(String(e));
    }
  }

  const toGlobal = global || !projectId;

  function create() {
    if (!draft) return;
    run(async () => {
      const file = await api.skillCreate(projectId, toGlobal, draft.name, draft.description);
      setDraft(null);
      await revealItemInDir(file);
    });
  }

  async function importFolder() {
    const picked = await pickPath({ directory: true, title: "Dossier du skill (il contient un SKILL.md)" });
    if (typeof picked !== "string") return;
    run(async () => setOpen(await api.skillImport(projectId, toGlobal, picked)));
  }

  async function remove(s: Skill) {
    const ok = await confirm({
      title: `Supprimer le skill ${s.name} ?`,
      message: `Le dossier ${s.dir} et tout ce qu'il contient sont supprimés. Ce n'est pas réversible.`,
      confirmLabel: "Supprimer",
      danger: true,
    });
    if (ok) run(() => api.skillRemove(projectId, s.dir));
  }

  const skills = data?.skills ?? [];

  return (
    <>
      <section className="space-y-3">
        <SectionTitle
          hint={
            <>
              Un skill est un dossier d'instructions pour un type de tâche (relire une PR, écrire une note de
              version, suivre ta charte). Le modèle ne reçoit que son nom et sa description ; il charge le reste
              quand la tâche s'y prête. Pour en demander un toi-même, tape{" "}
              <span className="font-mono">/nom-du-skill</span> au début de ton message.
            </>
          }
        >
          Skills disponibles
        </SectionTitle>
        {error && <p className="text-xs text-bad selectable">{error}</p>}
        {data && skills.length === 0 && <p className="text-xs text-faint">Aucun skill pour l'instant.</p>}
        <div className="space-y-1">
          {skills.map((s) => (
            <div key={s.dir} className="rounded-lg border border-line">
              <button
                className="w-full flex items-center gap-2 h-8 px-3 text-xs text-left hover:bg-hover"
                aria-expanded={open === s.dir}
                onClick={() => setOpen(open === s.dir ? null : s.dir)}
              >
                <span className="font-mono text-fg shrink-0">/{s.name}</span>
                <span className="text-faint shrink-0">{s.scope}</span>
                <span className="text-muted truncate min-w-0">{s.description}</span>
                <Chevron open={open === s.dir} className="ml-auto shrink-0 text-faint" />
              </button>
              {open === s.dir && (
                <div className="px-3 pb-2 space-y-2 text-xs">
                  <p className="text-muted leading-5 selectable">{s.description}</p>
                  <div className="text-faint font-mono truncate" title={s.dir}>
                    {s.dir}
                  </div>
                  <div className="flex gap-2">
                    <button className="btn btn-sm" onClick={() => revealItemInDir(s.dir).catch((e) => setError(String(e)))}>
                      <Eye className="w-3 h-3" /> Afficher le dossier
                    </button>
                    <button className="btn btn-sm" onClick={() => remove(s)}>
                      <Trash className="w-3 h-3" /> Supprimer
                    </button>
                  </div>
                </div>
              )}
            </div>
          ))}
        </div>
      </section>

      <section className="space-y-3">
        <SectionTitle
          hint={
            <>
              Même format que les skills de Claude : un dossier, un <span className="font-mono">SKILL.md</span> qui
              commence par <span className="font-mono">name</span> et <span className="font-mono">description</span>,
              et à côté les fichiers dont il parle. Les skills d'un projet vivent dans{" "}
              <span className="font-mono">.willy/skills</span> (et <span className="font-mono">.claude/skills</span>,
              lu aussi) ; les autres dans <span className="font-mono">{HOME_DIR}/skills</span>.
            </>
          }
        >
          Ajouter un skill
        </SectionTitle>
        {projectId && <ScopeToggle global={global} onChange={setGlobal} />}
        {draft ? (
          <div className="rounded-2xl border border-line p-3 space-y-3">
            <label className="block">
              <span className={label}>Nom</span>
              <input
                className={`${field} font-mono`}
                value={draft.name}
                placeholder="revue-de-pr"
                autoFocus
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </label>
            <label className="block">
              <span className={label}>Quand l'utiliser (c'est ce que le modèle lit pour décider de le charger)</span>
              <input
                className={field}
                value={draft.description}
                placeholder="Relire une pull request : sécurité, tests manquants, lisibilité"
                onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                onKeyDown={(e) => e.key === "Enter" && create()}
              />
            </label>
            <div className="flex gap-2">
              <button className="btn btn-primary" disabled={!draft.name.trim() || !draft.description.trim()} onClick={create}>
                Créer et ouvrir le dossier
              </button>
              <button className="btn" onClick={() => setDraft(null)}>
                Annuler
              </button>
            </div>
          </div>
        ) : (
          <div className="flex gap-2">
            <button className="btn" onClick={() => setDraft({ name: "", description: "" })}>
              <Plus /> Nouveau skill
            </button>
            <button className="btn" onClick={importFolder}>
              <Folder /> Importer un dossier…
            </button>
          </div>
        )}
      </section>
      {confirmNode}
    </>
  );
}
