import { useEffect, useState } from "react";

/**
 * Une colonne qu'on montre ou qu'on cache. Tant que l'utilisateur n'a rien choisi, elle suit la
 * largeur de la fenêtre (`wide`, une media query) ; son choix, une fois fait, est gardé.
 */
export function usePref(key: string, wide: string): [boolean, () => void] {
  const media = window.matchMedia(wide);
  const [isWide, setWide] = useState(media.matches);
  const [pref, setPref] = useState<boolean | null>(() => {
    const v = localStorage.getItem(key);
    return v === "1" ? true : v === "0" ? false : null;
  });
  useEffect(() => {
    const onChange = (e: MediaQueryListEvent) => setWide(e.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [wide]);
  const shown = pref ?? isWide;
  const toggle = () => {
    localStorage.setItem(key, shown ? "0" : "1");
    setPref(!shown);
  };
  return [shown, toggle];
}
