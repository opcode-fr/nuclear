# Spike 4 (provisoire) : un petit modèle apprend-il vraiment, par essais de variantes ?

Code jetable : `spike/learn`. Une seule machine, sans réseau. Chiffres bruts : `spike/learn/runs/*.log`.

## Montage
- Modèle lettre par lettre : les 8 lettres précédentes donnent la suivante (50 symboles). 23 762 poids en entiers 8 bits, calcul en entiers seulement.
- Entraînement par stratégies d'évolution : à chaque génération, N variantes (paires ± bruit) sont notées sur les mêmes 1 024 positions, puis la base suit les meilleures. Une variante = une graine, c'est ce qu'un nucléon recevrait.
- Corpus : *Vingt mille lieues sous les mers* (Gutenberg, domaine public), 90 % pour l'entraînement. Mesure sur les 10 % restants, jamais vus, et sur un autre livre (*Le Tour du monde en 80 jours*).
- Même calcul sur CPU (Rust) et GPU (WGSL, wgpu).

## Résultats (vérifié, container à 1 CPU, graine 1, 1 500 générations)
Bits par lettre sur le texte jamais vu (plus bas = mieux) :

| | fin du livre | autre livre | durée |
|---|---|---|---|
| fréquence des lettres seules | 4,34 | | |
| paires de lettres (bigramme) | 3,39 | | |
| 256 variantes | 3,48 | 3,61 | 4 min |
| 2 560 variantes | **3,08** | **3,28** | 39 min |

- Le modèle apprend : de 5,64 à 3,08 bits, sous le bigramme. Le texte généré passe du bruit à des mots français (« dans les », « le capitaine », « qui », ponctuation, tirets de dialogue), sans phrases sensées.
- Multiplier les variantes par 10 aide nettement : 3,08 contre 3,48 à génération égale ; à 256 variantes, la courbe plafonne vers 3,5.
- Déterminisme : CPU et GPU (Vulkan logiciel llvmpipe) donnent des scores identiques, contrôlés automatiquement toutes les 50 générations. Le score en entiers permet de démasquer un tricheur en rejouant une variante.

## Décision
- Suite sur le texte : ce modèle lettre par lettre reste la charge de travail de l'étape suivante, plutôt que le repli sur un jeu (choix de Brice).

## Pas encore mesuré
- Vitesse sur une vraie carte (seulement un GPU logiciel dans le container).
- Une seule graine : la variance entre essais reste à mesurer.
- Réglages (pas, bruit, décroissance) à peine explorés.
