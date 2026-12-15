import { lazy, Suspense, type ComponentType } from "react";

/**
 * Composant chargé à la première utilisation (terminaux, réglages, canevas, dialogues), pour garder
 * le démarrage léger. `load` renvoie l'export nommé du module ; rien ne s'affiche pendant le
 * chargement, qui se fait depuis le disque.
 */
export function lazyNamed<P extends object>(load: () => Promise<ComponentType<P>>) {
  const Inner = lazy(() => load().then((c) => ({ default: c })));
  return function Lazy(props: P) {
    return (
      <Suspense fallback={null}>
        <Inner {...props} />
      </Suspense>
    );
  };
}
