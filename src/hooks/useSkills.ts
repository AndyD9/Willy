import { useEffect, useState } from "react";
import { api, type Skill } from "../api";

/** Skills du projet ouvert, pour les proposer après « / ». */
export function useSkills(projectId: string | undefined) {
  const [skills, setSkills] = useState<Skill[]>([]);
  const loadSkills = () =>
    api
      .skillsList(projectId ?? null)
      .then((o) => setSkills(o.skills))
      .catch(() => setSkills([]));
  useEffect(() => {
    loadSkills();
  }, [projectId]);
  return { skills, loadSkills };
}
