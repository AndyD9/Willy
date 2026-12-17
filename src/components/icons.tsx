// Petites icônes SVG (traits 1.5 px à bouts ronds, 16 px), sans dépendance.
import type { ReactNode } from "react";

type P = { className?: string };
/** 16 px par défaut (index.css) ; une taille donnée à l'icône (`size-3`) l'emporte toujours. */
const base = "icon";

export function Svg({ className, children }: P & { children: ReactNode }) {
  return (
    <svg
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={`${base} ${className ?? ""}`}
    >
      {children}
    </svg>
  );
}

export const Clock = (p: P) => (
  <Svg {...p}>
    <circle cx="8" cy="8" r="5.5" />
    <path d="M8 5v3l2 1.5" />
  </Svg>
);
export const Plus = (p: P) => (
  <Svg {...p}>
    <path d="M8 3v10M3 8h10" />
  </Svg>
);
export const Folder = (p: P) => (
  <Svg {...p}>
    <path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z" />
  </Svg>
);
export const FileIcon = (p: P) => (
  <Svg {...p}>
    <path d="M4 2h5l3 3v9H4z M9 2v3h3" />
  </Svg>
);
export const Chat = (p: P) => (
  <Svg {...p}>
    <path d="M3 3.5h10v7H7l-3 2.5v-2.5H3z" />
  </Svg>
);
/** Deux bulles : le salon, où l'on discute à plusieurs. */
export const Room = (p: P) => (
  <Svg {...p}>
    <path d="M2 3h8v5.5H5.5L3.5 10.5v-2H2zM12 6h2v5.5h-1.5v2l-2-2H7V10.5" />
  </Svg>
);
/** Chevrons de code « </> ». */
export const Code = (p: P) => (
  <Svg {...p}>
    <path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5M9 3l-2 10" />
  </Svg>
);
export const Gear = (p: P) => (
  <Svg {...p}>
    <circle cx="8" cy="8" r="2" />
    <path d="M8 1.8v1.6M8 12.6v1.6M14.2 8h-1.6M3.4 8H1.8M12.4 3.6l-1.1 1.1M4.7 11.3l-1.1 1.1M12.4 12.4l-1.1-1.1M4.7 4.7 3.6 3.6" />
  </Svg>
);
export const Trash = (p: P) => (
  <Svg {...p}>
    <path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5" />
  </Svg>
);
export const ArrowUp = (p: P) => (
  <Svg {...p}>
    <path d="M8 13V3M4 7l4-4 4 4" />
  </Svg>
);
export const Stop = (p: P) => (
  <svg viewBox="0 0 16 16" className={`${base} ${p.className ?? ""}`}>
    <rect x="4" y="4" width="8" height="8" rx="1.5" fill="currentColor" />
  </svg>
);
export const Chevron = (p: P & { open?: boolean }) => (
  <Svg className={`${p.className ?? ""} transition-transform ${p.open ? "rotate-90" : ""}`}>
    <path d="M6 4l4 4-4 4" />
  </Svg>
);
export const Check = (p: P) => (
  <Svg {...p}>
    <path d="M3.5 8.5l3 3 6-7" />
  </Svg>
);
export const Cross = (p: P) => (
  <Svg {...p}>
    <path d="M4 4l8 8M12 4l-8 8" />
  </Svg>
);
export const Paperclip = (p: P) => (
  <Svg {...p}>
    <path d="M12.5 7.5 8 12a3 3 0 0 1-4.2-4.2l5-5a2 2 0 0 1 2.8 2.8l-5 5a1 1 0 0 1-1.4-1.4L9.5 5" />
  </Svg>
);
export const Terminal = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 3.5h11v9h-11zM5 6.5l2 1.5-2 1.5M8.5 10H11" />
  </Svg>
);
export const Search = (p: P) => (
  <Svg {...p}>
    <circle cx="7" cy="7" r="4" />
    <path d="M10 10l3.5 3.5" />
  </Svg>
);
export const Pencil = (p: P) => (
  <Svg {...p}>
    <path d="M10.5 2.5l3 3L6 13H3v-3z" />
  </Svg>
);
/** Punaise : un passage épinglé. */
export const Pin = (p: P) => (
  <Svg {...p}>
    <path d="M5.5 2.5h5v4l2 2.5h-9l2-2.5zM8 9v4.5" />
  </Svg>
);
/** Flèche qui revient vers la gauche : la session d'où vient celle-ci. */
export const Reply = (p: P) => (
  <Svg {...p}>
    <path d="M6.5 3.5L3 7l3.5 3.5M3 7h6.5a3.5 3.5 0 0 1 3.5 3.5V13" />
  </Svg>
);
/** Filet de citation à gauche de deux lignes : citer un message ou un passage. */
export const Quote = (p: P) => (
  <Svg {...p}>
    <path d="M3.5 3.5v9M6.5 5.5h6M6.5 8h6M6.5 10.5h4" />
  </Svg>
);
/** Étincelle à huit branches : les réponses de Claude. */
export const Spark = (p: P) => (
  <Svg {...p}>
    <path d="M8 2v3.5M8 10.5V14M2 8h3.5M10.5 8H14M3.8 3.8l2.4 2.4M9.8 9.8l2.4 2.4M3.8 12.2l2.4-2.4M9.8 6.2l2.4-2.4" />
  </Svg>
);
export const Bot = (p: P) => (
  <Svg {...p}>
    <rect x="3" y="5" width="10" height="8" rx="2" />
    <path d="M8 2.5V5M6 9h.01M10 9h.01" />
  </Svg>
);
export const ListCheck = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 4l1 1 2-2M2.5 9l1 1 2-2M8 4.5h5.5M8 9.5h5.5M8 13h5.5" />
  </Svg>
);
export const Spinner = (p: P) => (
  <svg viewBox="0 0 16 16" className={`${base} spin ${p.className ?? ""}`} fill="none">
    <circle cx="8" cy="8" r="6" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
    <path d="M14 8a6 6 0 0 0-6-6" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
  </svg>
);
export const Branch = (p: P) => (
  <Svg {...p}>
    <circle cx="5" cy="3.5" r="1.5" />
    <circle cx="5" cy="12.5" r="1.5" />
    <circle cx="11" cy="5.5" r="1.5" />
    <path d="M5 5v6M11 7c0 2.5-6 2-6 4" />
  </Svg>
);
export const Book = (p: P) => (
  <Svg {...p}>
    <path d="M3 3h4a1.5 1.5 0 0 1 1.5 1.5V13A1.5 1.5 0 0 0 7 11.5H3zM13 3H9.5A1.5 1.5 0 0 0 8 4.5V13a1.5 1.5 0 0 1 1.5-1.5H13z" />
  </Svg>
);
export const Diff = (p: P) => (
  <Svg {...p}>
    <path d="M5 2.5v6M2 5.5h6M8 11.5h6M10.5 2.5l3 3-3 3" />
  </Svg>
);
export const Columns = (p: P) => (
  <Svg {...p}>
    <rect x="2.5" y="3" width="4.5" height="10" rx="1" />
    <rect x="9" y="3" width="4.5" height="10" rx="1" />
  </Svg>
);
export const Refresh = (p: P) => (
  <Svg {...p}>
    <path d="M13 8a5 5 0 1 1-1.5-3.5M13 2.5V5h-2.5" />
  </Svg>
);
export const Laptop = (p: P) => (
  <Svg {...p}>
    <rect x="3" y="3.5" width="10" height="7" rx="1" />
    <path d="M1.5 12.5h13" />
  </Svg>
);
export const Note = (p: P) => (
  <Svg {...p}>
    <path d="M3.5 2.5h9v7l-3 3h-6zM9.5 12.5v-3h3" />
  </Svg>
);
export const Copy = (p: P) => (
  <Svg {...p}>
    <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
    <path d="M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" />
  </Svg>
);
export const More = (p: P) => (
  <Svg {...p}>
    <path d="M3.5 8h.01M8 8h.01M12.5 8h.01" strokeWidth={2.4} />
  </Svg>
);
export const ArrowDown = (p: P) => (
  <Svg {...p}>
    <path d="M8 3v10M4 9l4 4 4-4" />
  </Svg>
);
export const Globe = (p: P) => (
  <Svg {...p}>
    <circle cx="8" cy="8" r="5.5" />
    <path d="M2.5 8h11M8 2.5c-2 2-2 9 0 11M8 2.5c2 2 2 9 0 11" />
  </Svg>
);
export const Frames = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 3.5h5v9h-5zM9.5 3.5h4v4h-4zM9.5 9.5h4v3h-4z" />
  </Svg>
);
export const External = (p: P) => (
  <Svg {...p}>
    <path d="M9.5 3.5h3v3M12.5 3.5 7.5 8.5M11 9.5v3h-7.5V5h3" />
  </Svg>
);
/** Le clavier : le bot qui l'a peut modifier les fichiers. */
export const Keyboard = (p: P) => (
  <Svg {...p}>
    <rect x="1.5" y="4" width="13" height="8" rx="1.5" />
    <path d="M4.5 6.75h.01M8 6.75h.01M11.5 6.75h.01M5 9.5h6" />
  </Svg>
);
/** Le superviseur d'un salon. */
export const Star = (p: P) => (
  <Svg {...p}>
    <path d="m8 2 1.8 3.8 4.2.5-3.1 2.9.8 4.1L8 11.3l-3.7 2 .8-4.1L2 6.3l4.2-.5z" />
  </Svg>
);
export const Eye = (p: P) => (
  <Svg {...p}>
    <path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z" />
    <circle cx="8" cy="8" r="2" />
  </Svg>
);
export const Home = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 7.5 8 3l5.5 4.5V13a1 1 0 0 1-1 1H10V10H6v4H3.5a1 1 0 0 1-1-1z" />
  </Svg>
);
/** Replier ou déplier la barre latérale. */
export const PanelLeft = (p: P) => (
  <Svg {...p}>
    <rect x="2" y="3" width="12" height="10" rx="2" />
    <path d="M6.5 3v10" />
  </Svg>
);
/** Connecteurs (serveurs MCP) : une prise. */
export const Plug = (p: P) => (
  <Svg {...p}>
    <path d="M6 2v3M10 2v3M4 5h8v2.5a4 4 0 0 1-8 0zM8 11.5V14" />
  </Svg>
);
/** Serveur de modèles. */
export const Server = (p: P) => (
  <Svg {...p}>
    <rect x="2" y="2.5" width="12" height="4.5" rx="1.5" />
    <rect x="2" y="9" width="12" height="4.5" rx="1.5" />
    <path d="M5 4.75h.01M5 11.25h.01" />
  </Svg>
);
/** Réglages : des curseurs. */
export const Sliders = (p: P) => (
  <Svg {...p}>
    <path d="M2.5 4h6M11.5 4h2M2.5 8h2M7.5 8h6M2.5 12h7.5M13 12h.5" />
    <circle cx="10" cy="4" r="1.5" />
    <circle cx="6" cy="8" r="1.5" />
    <circle cx="11.5" cy="12" r="1.5" />
  </Svg>
);
/** Un processeur : le modèle. */
export const Chip = (p: P) => (
  <Svg {...p}>
    <rect x="4" y="4" width="8" height="8" rx="1.5" />
    <path d="M6.5 2v2M9.5 2v2M6.5 12v2M9.5 12v2M2 6.5h2M2 9.5h2M12 6.5h2M12 9.5h2" />
  </Svg>
);
/** Deux chevrons empilés : un choix dans une liste. */
export const UpDown = (p: P) => (
  <Svg {...p}>
    <path d="m5 6 3-3 3 3M5 10l3 3 3-3" />
  </Svg>
);
export const ArrowLeft = (p: P) => (
  <Svg {...p}>
    <path d="M13 8H3M7 4 3 8l4 4" />
  </Svg>
);
export const ArrowRight = (p: P) => (
  <Svg {...p}>
    <path d="M3 8h10M9 4l4 4-4 4" />
  </Svg>
);
export const Info = (p: P) => (
  <Svg {...p}>
    <circle cx="8" cy="8" r="6" />
    <path d="M8 7.5V11M8 5h.01" />
  </Svg>
);
/** Resserrer : compacter le contexte. */
export const Shrink = (p: P) => (
  <Svg {...p}>
    <path d="M3 9.5h3.5V13M13 6.5H9.5V3M9.5 6.5 14 2M2 14l4.5-4.5" />
  </Svg>
);
