// Les icônes que l'app du Mac n'a pas.
import { Svg } from "../../src/components/icons";

type P = { className?: string };

export const Back = (p: P) => (
  <Svg {...p}>
    <path d="M10 4l-4 4 4 4" />
  </Svg>
);
/** Pas de liaison. */
export const Off = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 6.5a8 8 0 0 1 11 0M4.8 9a4.6 4.6 0 0 1 6.4 0M8 12h.01M3 3l10 10" />
  </Svg>
);
/** Face ID. */
export const Face = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 5V3.5a1 1 0 0 1 1-1H5M11 2.5h1.5a1 1 0 0 1 1 1V5M13.5 11v1.5a1 1 0 0 1-1 1H11M5 13.5H3.5a1 1 0 0 1-1-1V11M5.8 6.2v.8M10.2 6.2v.8M8 6.2v2.2h-.6M6 10.4c1.2.9 2.8.9 4 0" />
  </Svg>
);
