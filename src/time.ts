// Dates et durées telles que Willy les écrit, sur le Mac comme sur le téléphone.

/** Ancienneté courte d'une date (ms) : « à l'instant », « 12 min », « 3 h », « 2 j ». */
export function ago(ms: number) {
  const s = (Date.now() - ms) / 1000;
  if (s < 60) return "à l'instant";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} j`;
}

/** Groupe de la liste des sessions selon le jour de la dernière activité, par rapport à `now`. */
export function dayGroup(ms: number, now = Date.now()) {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const day = 86400000;
  if (ms >= start.getTime()) return "Aujourd'hui";
  if (ms >= start.getTime() - day) return "Hier";
  if (ms >= start.getTime() - 6 * day) return "Cette semaine";
  return "Plus ancien";
}

/** Heure d'une activité du jour (« 14:05 »), sinon son âge (« 3 j »). */
export function clockOrAgo(ms: number, now = Date.now()) {
  const d = new Date(ms);
  const today = new Date(now).toDateString() === d.toDateString();
  return today ? d.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" }) : ago(ms);
}

/** L'ancienneté, en phrase : « à l'instant », « il y a 12 min ». */
export function since(ms: number) {
  const a = ago(ms);
  return a === "à l'instant" ? a : `il y a ${a}`;
}

/** Temps de travail d'une session : « 42 s », « 12 min », « 1 h 05 ». Vide sous la seconde. */
export function formatWork(ms: number) {
  const s = Math.floor(ms / 1000);
  if (s < 1) return "";
  if (s < 60) return `${s} s`;
  const min = Math.floor(s / 60);
  if (min < 60) return `${min} min`;
  return `${Math.floor(min / 60)} h ${String(min % 60).padStart(2, "0")}`;
}
