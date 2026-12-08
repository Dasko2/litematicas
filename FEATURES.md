# Inventaire des fonctions de Litematica

Source : `maruohon/litematica`, branche `ornithe/1.12.2` (dernier commit 27efd02, 2026-10-18), version 0.40.1, dépendant de malilib 0.60.2. C'est la seule branche « réécriture » encore présente dans le dépôt : les anciennes branches Fabric sont sous `pre-rewrite/`.

Taille : 238 fichiers Java, environ 43 000 lignes.

## Chiffres relevés dans le code

- 136 options de configuration (`Configs.java`), réparties en catégories : générique, visuels, couleurs, listes, infos/HUD, rappels, etc.
- 70 raccourcis clavier (`Hotkeys.java`).
- 9 modes d'outil (`ToolMode`) : sélection de zone, placement de schéma, remplissage, remplacement de bloc, collage de schéma, collage en grille, déplacement, suppression, édition de schéma.
- 6 types de schéma (`SchematicType`) : Litematica, Schematica, Sponge, vanilla (`.nbt`), Structurize, monde Indev.
- 32 écrans à la racine du package `gui` (plus des widgets et listes) : menu principal, configuration, navigateurs de schémas et de zones, liste des placements, paramètres de placement et de sous-région, grille de placement, liste de matériaux, vérificateur, gestionnaire de tâches, projets VCS de schémas, éditeur de couches de rendu, etc.

## Découpage par package (lignes)

| Package | Lignes | Rôle |
|---|---|---|
| `schematic` (+ `placement`, `container`, `util`, `verifier`, `projects`) | ~13 000 | Formats, placements, transformations, vérificateur, projets versionnés |
| `gui` (+ `widget`, `util`) | ~9 500 | Écrans et widgets |
| `render` (+ `schematic`, `infohud`) | ~6 700 | Rendu fantôme par chunk, overlays, HUD |
| `util` | ~4 000 | Utilitaires (placement facile, pick block, inventaire…) |
| `scheduler` | ~2 400 | Tâches étalées dans le temps (collage, remplissage, comptage) |
| `selection` | ~1 650 | Zones de sélection et boîtes |
| `config` | ~1 400 | Options et raccourcis |
| `materials` | ~1 600 | Liste de matériaux |
| `data`, `world`, `network`, `task`, `tool`, `event`, `input`, `mixin` | ~2 700 | Données persistantes, monde de schéma, accroches |

## Dépendance à malilib

Litematica s'appuie fortement sur malilib : configuration et hotkeys, widgets et écrans, listes, boutons, messages à l'écran, positions et wrappers de jeu (118 imports du seul `malilib.util.game.wrap`). Un port fidèle demande donc aussi un équivalent de ces briques sur Sunrise, ou leur adaptation à l'API d'écrans de Sunrise.

## Parties du code très liées à Minecraft 1.12.2

`render/schematic` (15 fichiers) reprend le rendu de chunks vanilla de 1.12.2 (VBO, `RenderGlobal`). Sur Sunrise, ce sera à réécrire autour des hooks de rendu de l'API de mods, pas à traduire ligne à ligne.
