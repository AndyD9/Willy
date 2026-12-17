# Essai de la liaison téléphone → Mac

Code jetable : étape 0 de [docs/PLAN-mobile.md](../../docs/PLAN-mobile.md), à supprimer une fois l'essai
conclu. Rien de Willy n'y passe, et aucune adresse IP n'est affichée.

Il faut deux Mac Apple Silicon sur **deux réseaux différents** : l'un sur la box, l'autre sur le partage
de connexion du téléphone. Construire, puis copier `liaison` sur le second (`scp`, ou AirDrop suivi de
`xattr -d com.apple.quarantine liaison`) :

```bash
cargo build --release && cp target/release/liaison .
```

Sur le Mac « distant », qui affiche sa clé :

```bash
./liaison mac
```

Sur l'autre, avec cette clé :

```bash
./liaison telephone <clé>
```

```bash
./liaison telephone <clé> --relais
```

```bash
./liaison telephone <clé> --suivre
```

Pendant `--suivre`, passer du partage de connexion au Wi-Fi et retour, puis mettre la machine en veille
une minute. Chaque coupure s'affiche avec sa durée.
