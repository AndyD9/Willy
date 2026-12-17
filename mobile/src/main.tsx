import { Component, StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "../../src/theme";
import { App } from "./App";
import { phone } from "./phone";
import { Phone } from "./state";
import "./index.css";

const state = new Phone(phone);
state.start();
document.addEventListener("visibilitychange", () => (document.hidden ? state.hide() : state.wake()));

// Le clavier d'iOS recouvre la page au lieu de la réduire : l'app prend la hauteur qui reste.
const view = window.visualViewport;
const fit = () => {
  document.documentElement.style.setProperty("--height", `${view?.height ?? window.innerHeight}px`);
  window.scrollTo(0, 0);
};
view?.addEventListener("resize", fit);
fit();

/** Un écran qui plante laisserait l'app blanche, et sur un téléphone rien ne permet de la recharger. */
class Safe extends Component<{ children: ReactNode }, { message: string | null }> {
  state = { message: null };
  static getDerivedStateFromError = (e: unknown) => ({ message: String(e) });
  render() {
    if (this.state.message === null) return this.props.children;
    return (
      <main className="flex flex-col gap-4 h-(--height) justify-center bg-canvas p-4 text-fg">
        <h1 className="title">L'app s'est arrêtée</h1>
        <p className="text-muted wrap-anywhere selectable">Willy continue sur ton Mac. {this.state.message}</p>
        <button className="tap tap-ink" onClick={() => window.location.reload()}>
          Rouvrir
        </button>
      </main>
    );
  }
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Safe>
      <App phone={state} />
    </Safe>
  </StrictMode>,
);
