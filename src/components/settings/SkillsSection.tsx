import { useEffect, useState } from "react";
import { open as pickPath } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type Skill, type SkillsOverview } from "../../api";
import { HOME_DIR } from "../../appId";
import { useConfirm } from "../Confirm";
import { Buttons, Expand, Group, Input, Note, Row, ScopeChoice, Value, scopeLabel } from "./fields";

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
      <Group
        title="Tes skills"
        actions={
          <>
            {projectId && <ScopeChoice global={global} onChange={setGlobal} />}
            <button className="btn" onClick={importFolder}>
              Importer…
            </button>
            <button className="btn btn-primary" disabled={!!draft} onClick={() => setDraft({ name: "", description: "" })}>
              Nouveau skill
            </button>
          </>
        }
      >
        {error && <Note tone="bad">{error}</Note>}
        {draft && (
          <div className="rules bg-panel">
            <Row label="Nom" desc="Ce que tu tapes après « / ».">
              <Input
                aria-label="Nom du skill"
                className="font-mono"
                value={draft.name}
                placeholder="revue-de-pr"
                autoFocus
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </Row>
            <Row label="Quand l'utiliser" desc="Ce que le modèle lit pour décider de le charger.">
              <Input
                aria-label="Quand l'utiliser"
                value={draft.description}
                placeholder="Relire une pull request"
                onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                onKeyDown={(e) => e.key === "Enter" && create()}
              />
            </Row>
            <Buttons>
              <button className="btn" onClick={() => setDraft(null)}>
                Annuler
              </button>
              <button className="btn btn-primary" disabled={!draft.name.trim() || !draft.description.trim()} onClick={create}>
                Créer et ouvrir le dossier
              </button>
            </Buttons>
          </div>
        )}
        {data && skills.length === 0 && !draft && <Note>Aucun skill pour l'instant.</Note>}
        {skills.map((s) => (
          <Row
            key={s.dir}
            mono
            label={`/${s.name}`}
            desc={<span className="block truncate">{s.description}</span>}
            below={
              open === s.dir && (
                <div className="rule-t bg-panel">
                  <div className="flex flex-col gap-2 px-4 pt-3 pb-2 text-xs leading-5">
                    <p className="text-muted selectable">{s.description}</p>
                    <p className="text-faint font-mono break-all selectable">{s.dir}</p>
                  </div>
                  <Buttons>
                    <button className="btn btn-danger" onClick={() => remove(s)}>
                      Supprimer…
                    </button>
                    <button className="btn" onClick={() => revealItemInDir(s.dir).catch((e) => setError(String(e)))}>
                      Afficher le dossier
                    </button>
                  </Buttons>
                </div>
              )
            }
          >
            <Value>{scopeLabel(s.scope)}</Value>
            <Expand label={`Détails de /${s.name}`} open={open === s.dir} onClick={() => setOpen(open === s.dir ? null : s.dir)} />
          </Row>
        ))}
      </Group>
      <Group title="Comment ça marche">
        <Row
          label="Un skill, c'est un dossier d'instructions"
          desc="Le modèle le charge quand la tâche s'y prête."
          more={
            <>
              Au départ, il n'en reçoit que le nom et la description. Pour en demander un toi-même, tape <span className="font-mono">/nom-du-skill</span> au
              début de ton message. Même format que les skills de Claude : un <span className="font-mono">SKILL.md</span> qui commence par{" "}
              <span className="font-mono">name</span> et <span className="font-mono">description</span>, et à côté les fichiers dont il parle. Ceux d'un
              projet vivent dans <span className="font-mono">.willy/skills</span> (<span className="font-mono">.claude/skills</span> est lu aussi), les
              autres dans <span className="font-mono">{HOME_DIR}/skills</span>.
            </>
          }
        />
      </Group>
      {confirmNode}
    </>
  );
}
