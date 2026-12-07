import { useEffect, useRef, useState, type UIEvent } from "react";

/** Défilement automatique du fil tant que l'utilisateur est en bas ; bouton pour y revenir sinon. */
export function useStickToBottom(sessionId: string | undefined) {
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  /** Le fil n'est pas en bas : bouton pour y revenir. */
  const [awayFromBottom, setAwayFromBottom] = useState(false);

  useEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  });
  useEffect(() => {
    stick.current = true;
    setAwayFromBottom(false);
  }, [sessionId]);

  function onScroll(e: UIEvent<HTMLDivElement>) {
    const el = e.currentTarget;
    stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
    if (awayFromBottom === stick.current) setAwayFromBottom(!stick.current);
  }

  function scrollToBottom() {
    const el = scroller.current;
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }

  return { scroller, awayFromBottom, onScroll, scrollToBottom };
}
