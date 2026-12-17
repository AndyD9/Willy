// « Téléphone » : les téléphones reliés à ce Mac, en ajouter un par QR code, les retirer.
import { useEffect, useRef, useState } from "react";
import { api, type Phone, type PhoneInvite, type PhonesInfo } from "../../api";
import { APP_NAME } from "../../appId";
import { since } from "../../time";
import { follow } from "../../backend";
import { useConfirm } from "../Confirm";
import { Buttons, Group, Note, Row, Value } from "./fields";

const RIGHTS = `Il lit tes projets et tes sessions, écrit à ${APP_NAME}, répond oui ou non à ses demandes d'accord et arrête son travail. Il n'a ni terminal, ni réglages, ni connecteurs, ni mots de passe ; il ne supprime rien et n'autorise jamais « toujours ».`;

export function PhoneSection() {
  const [info, setInfo] = useState<PhonesInfo | null>(null);
  const [invite, setInvite] = useState<PhoneInvite | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [confirm, confirmNode] = useConfirm();

  const fail = (e: unknown) => setFailure(String(e));
  const read = () => api.phonesInfo().then(setInfo, fail);
  useEffect(() => {
    void read();
    const stop = follow("phones", read);
    // Le Mac perd ou retrouve Internet sans que rien ne l'annonce.
    const timer = setInterval(read, 5000);
    return () => {
      stop();
      clearInterval(timer);
    };
  }, []);

  // Le code a servi, ou n'est plus valable.
  const waiting = invite && info?.inviting ? invite : null;
  const last = useRef(waiting);
  last.current = waiting;
  // Quitter la page retire le QR code de l'écran : il ne doit plus rien valoir.
  useEffect(() => () => void (last.current && api.phoneInviteCancel()), []);

  async function add() {
    setFailure(null);
    setPreparing(true);
    try {
      const next = await api.phoneInvite();
      await read();
      setInvite(next);
    } catch (e) {
      fail(e);
    } finally {
      setPreparing(false);
    }
  }

  async function remove(phone: Phone) {
    const ok = await confirm({
      title: `Retirer ${phone.name} ?`,
      message: "Sa liaison est coupée tout de suite. Pour revenir, il devra lire un nouveau QR code.",
      confirmLabel: "Retirer",
      danger: true,
    });
    if (ok) await api.phoneRemove(phone.key).catch(fail);
  }

  if (!info) return failure && <Note tone="bad">{failure}</Note>;
  const { asking, phones } = info;
  const error = failure ?? info.error;
  return (
    <>
      <Group
        title="Téléphones"
        actions={
          <button className="btn btn-primary" disabled={preparing || !!waiting || !!asking} onClick={add}>
            {preparing ? "Préparation…" : "Ajouter un téléphone"}
          </button>
        }
      >
        {error && <Note tone="bad">{error}</Note>}
        {asking && (
          <div className="bg-panel">
            <Row label={`« ${asking.name} » veut se relier à ce Mac`} desc="N'autorise que si ton téléphone affiche le même nombre." more={RIGHTS}>
              <span className="px-2 font-mono text-xl">{asking.number}</span>
            </Row>
            <Buttons>
              <button className="btn" onClick={() => api.phoneAnswer(asking.key, false).catch(fail)}>
                Refuser
              </button>
              <button className="btn btn-primary" onClick={() => api.phoneAnswer(asking.key, true).catch(fail)}>
                Autoriser
              </button>
            </Buttons>
          </div>
        )}
        {waiting && <Invitation key={waiting.link} invite={waiting} onCancel={() => api.phoneInviteCancel().catch(fail)} />}
        {phones.map((p) => (
          <Row
            key={p.key}
            label={p.name}
            dot={{ color: p.linked ? "bg-ok" : "bg-faint", title: p.linked ? "Relié" : "Hors liaison" }}
            desc={p.linked ? "Relié" : `Vu ${since(p.seen * 1000)}`}
          >
            <button className="btn" onClick={() => remove(p)}>
              Retirer
            </button>
          </Row>
        ))}
        {phones.length === 0 && !waiting && !asking && <Note>Aucun téléphone. Tant qu'il n'y en a pas, ce Mac n'écoute rien.</Note>}
      </Group>
      {phones.length > 0 && (
        <Group title="Liaison">
          <Row
            label="Ce Mac"
            desc="Chiffrée de bout en bout, par Internet. Aucun port à ouvrir."
            more={`Le téléphone parle à ce Mac en direct quand c'est possible, sinon par un relais qui ne peut rien lire. ${APP_NAME} doit être ouvert et le Mac éveillé (Réglages → Système). ${RIGHTS}`}
          >
            <Value tone={info.online ? "ok" : "faint"}>{info.online ? "Joignable" : "Pas joignable"}</Value>
          </Row>
        </Group>
      )}
      {confirmNode}
    </>
  );
}

/** Le QR code à lire avec le téléphone, et le temps qu'il lui reste. */
function Invitation({ invite, onCancel }: { invite: PhoneInvite; onCancel: () => void }) {
  const [left, setLeft] = useState(invite.seconds);
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    const end = Date.now() + invite.seconds * 1000;
    const timer = setInterval(() => setLeft(Math.max(0, Math.ceil((end - Date.now()) / 1000))), 1000);
    return () => clearInterval(timer);
  }, [invite]);

  async function copy() {
    await navigator.clipboard.writeText(invite.link);
    setCopied(true);
  }

  /** Marge blanche autour du code, en carrés : sans elle, un appareil photo le lit mal. */
  const quiet = 4;
  const side = invite.size + quiet * 2;
  return (
    <div className="flex flex-wrap items-center gap-4 p-4 bg-panel">
      {/* Noir sur blanc dans les deux thèmes : inversé, beaucoup d'appareils ne le lisent pas. */}
      <svg role="img" aria-label="QR code à lire avec le téléphone" viewBox={`0 0 ${side} ${side}`} shapeRendering="crispEdges" className="size-44 shrink-0 rounded-md bg-white">
        <path transform={`translate(${quiet} ${quiet})`} d={invite.path} fill="#000" />
      </svg>
      <div className="flex-[1_1_12rem] min-w-0 flex flex-col items-start gap-2">
        <p className="text-sm font-medium">Lis ce code avec {APP_NAME} sur ton téléphone</p>
        <p className="text-xs leading-5 text-muted">Tu confirmeras ensuite ici. Le code ne sert qu'une fois.</p>
        <p className="text-xs text-faint" role="timer">
          Valable encore {Math.floor(left / 60)} min {String(left % 60).padStart(2, "0")} s
        </p>
        <div className="flex flex-wrap gap-2 pt-2">
          <button className="btn" onClick={onCancel}>
            Annuler
          </button>
          <button className="btn" onClick={copy}>
            {copied ? "Copié" : "Copier le lien"}
          </button>
        </div>
      </div>
    </div>
  );
}
