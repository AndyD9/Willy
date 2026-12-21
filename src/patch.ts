/** Ce qui change dans un réglage : des valeurs, ou de quoi les calculer d'après les réglages du moment. */
export type Patch<T> = Partial<T> | ((now: T) => Partial<T>);

/**
 * Applique un changement. Calculé d'après `now`, il n'efface pas ce qui a changé depuis l'affichage : un
 * essai de modèle, par exemple, répond après plusieurs secondes.
 */
export const patched = <T extends object>(now: T, patch: Patch<T>): T => ({ ...now, ...(typeof patch === "function" ? patch(now) : patch) });
