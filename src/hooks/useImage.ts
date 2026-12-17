import { useEffect, useState } from "react";

const MIME: Record<string, string> = { jpg: "image/jpeg", gif: "image/gif", webp: "image/webp" };

/** Adresse locale (blob:) d'une image gardée par Willy ; null tant qu'elle n'est pas lue, false si elle manque. */
export function useImage(name: string, load: (name: string) => Promise<ArrayBuffer>) {
  const [url, setUrl] = useState<string | false | null>(null);
  useEffect(() => {
    let made: string | null = null;
    let gone = false;
    load(name)
      .then((bytes) => {
        if (gone) return;
        made = URL.createObjectURL(new Blob([bytes], { type: MIME[name.split(".").pop() ?? ""] ?? "image/png" }));
        setUrl(made);
      })
      .catch(() => !gone && setUrl(false));
    return () => {
      gone = true;
      if (made) URL.revokeObjectURL(made);
    };
    // `load` change à chaque rendu de l'application : seule l'image compte.
  }, [name]);
  return url;
}
