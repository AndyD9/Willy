import { useEffect, useState } from "react";

/** L'élément que rend `find` est-il entièrement à l'écran ? `key` : ce qui en fait chercher un autre. */
export function useOnScreen(key: string | undefined, find: () => Element | null | undefined) {
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    setSeen(false);
    const el = key ? find() : null;
    if (!el) return;
    const observer = new IntersectionObserver(([entry]) => setSeen(entry.isIntersecting), { threshold: 0.9 });
    observer.observe(el);
    return () => observer.disconnect();
  }, [key]);
  return seen;
}
