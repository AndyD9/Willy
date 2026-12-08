# Willy — règles de travail

## Dette technique après chaque changement

À la fin de chaque nouvelle fonctionnalité ou correction, avant de proposer le commit :

1. Lancer le skill `/engineering:tech-debt` sur le périmètre touché (fichiers modifiés et code voisin).
2. Corriger tout de suite la dette introduite par le changement lui-même.
3. Lister le reste (dette déjà là, ou hors périmètre) dans le récapitulatif, classé par priorité, sans le corriger sans accord.

Pas d'exception pour les petits correctifs : une passe courte suffit, mais elle a lieu.
