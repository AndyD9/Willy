# Willy — règles de travail

## Dette technique après chaque changement

À la fin de chaque nouvelle fonctionnalité ou correction, avant de proposer le commit :

1. Lancer le skill `/engineering:tech-debt` sur le périmètre touché (fichiers modifiés et code voisin).
2. Corriger tout de suite toute dette trouvée, qu'elle vienne du changement ou qu'elle ait été là avant : pas besoin de demander.
3. Ne lister dans le récapitulatif, classé par priorité, que ce qui ne peut pas être corrigé dans la foulée (gros chantier, choix de produit à faire, action risquée ou irréversible), en disant pourquoi.

La règle vaut aussi hors de cette passe : une dette croisée en travaillant se corrige dès qu'elle est trouvée.

Pas d'exception pour les petits correctifs : une passe courte suffit, mais elle a lieu.
