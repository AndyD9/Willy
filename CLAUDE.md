# Willy — règles de travail

## Dette technique après chaque changement

À la fin de chaque nouvelle fonctionnalité ou correction, avant de proposer le commit :

1. Lancer le skill `/engineering:tech-debt` sur le périmètre touché (fichiers modifiés et code voisin).
2. Corriger tout de suite la dette trouvée : celle que le changement introduit, et celle qui était déjà là dans le périmètre.
3. Repasser tant qu'il en reste. Ne lister dans le récapitulatif que ce qui ne peut pas être corrigé sans décision (choix de produit, action irréversible, hors du dépôt).

Pas d'exception pour les petits correctifs : une passe courte suffit, mais elle a lieu.
