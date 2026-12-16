import { useEffect, useRef, useState, type UIEvent } from "react";

/** À cette distance du bas (px), on y est encore. */
const NEAR = 80;

/** Défilement automatique du fil tant que l'utilisateur est en bas ; bouton pour y revenir sinon. */
export function useStickToBottom(sessionId: string | undefined) {
  const [el, setEl] = useState<HTMLDivElement | null>(null);
  const stick = useRef(true);
  const lastTop = useRef(0);
  /** Le fil n'est pas en bas : bouton pour y revenir. */
  const [awayFromBottom, setAwayFromBottom] = useState(false);

  const follow = () => {
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  };
  useEffect(follow);
  // Le fil grandit aussi sans nouveau rendu : une image qui finit de charger.
  useEffect(() => {
    const content = el?.firstElementChild;
    if (!content) return;
    const grown = new ResizeObserver(follow);
    grown.observe(content);
    return () => grown.disconnect();
  }, [el]);
  useEffect(() => {
    stick.current = true;
    lastTop.current = 0;
    setAwayFromBottom(false);
  }, [sessionId]);

  function onScroll(e: UIEvent<HTMLDivElement>) {
    const { scrollHeight, scrollTop, clientHeight } = e.currentTarget;
    const near = scrollHeight - scrollTop - clientHeight < NEAR;
    // On ne quitte le bas qu'en remontant : si le bas s'éloigne tout seul, le fil le suit.
    if (near) stick.current = true;
    else if (scrollTop < lastTop.current) stick.current = false;
    lastTop.current = scrollTop;
    setAwayFromBottom(!stick.current);
  }

  function scrollToBottom() {
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }

  return { scroller: setEl, awayFromBottom, onScroll, scrollToBottom };
}
