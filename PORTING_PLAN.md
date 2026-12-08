# Litematica pour Sunrise : plan de portage

Objectif : reproduire Litematica (maruohon/litematica) pour Sunrise, avec la parité maximale des fonctions.

## Constat sur Sunrise (lu dans la doc officielle, 2026-12-08)

- Les mods Java (Fabric/Forge/NeoForge) ne tournent pas sur Sunrise : il faut une réécriture en Rust.
- Un mod natif (`.smod`) est un crate Rust qui utilise `sunrise-mod-api` (`mod_api`) : hooks sur le trait `Hooks`, `Part`, attachments, `ClientHost` / `ServerHost`. Outil : `cargo sunrise-mod new|check|build|run`.
- L'API des mods natifs est marquée **expérimentale**. Sa référence complète est la rustdoc de `sunrise-mod-api` (`cargo doc -p sunrise-mod-api --no-deps --open` depuis un checkout de Sunrise).
- Hooks et méthodes client déjà vus dans la doc : `block_highlight`, `add_section_geometry`, `ClientHost::set_block_extra_models`, `client_block_changed`, `client_chunk_load`, `client_pick`, `command`, `client_chat`, `observed_screen_id()`, `input_options()`.
- Les hooks de rendu n'ont **pas de host** : un mod ne peut pas y lire ni modifier l'état du jeu directement.
- Les écrans, le HUD et les touches vanilla ont des pages de guide, mais leur détail n'a pas pu être lu pour l'instant.

## Correspondance Litematica → Sunrise (à valider avec la rustdoc)

| Fonction Litematica | Appui possible dans Sunrise | État |
|---|---|---|
| Lire/écrire `.litematic`, `.schematic`, `.nbt` | Aucun : Rust pur (`litematica-core`) | `.litematic` fait |
| Placements, sous-régions, rotation, miroir | Rust pur | à faire |
| Overlay fantôme du schéma | `add_section_geometry` ou `set_block_extra_models` | à vérifier |
| Contours, boîtes de sélection | `block_highlight` ou géométrie de section | à vérifier |
| Vérificateur (blocs manquants/faux/en trop) | `client_block_changed`, lecture client des blocs | à vérifier |
| Interface (menus, listes, boutons) | API d'écrans/HUD | à lire |
| Raccourcis clavier configurables | API de touches | à lire |
| Outils créatifs (coller, remplir, cloner, supprimer) | `ServerHost` en solo, commandes | à vérifier |
| Mode Easy Place / Impression | `client_pick`, interactions client | à vérifier |
| Configuration | Fichiers de config du mod | à lire |

## Étapes

1. **Noyau du format** (`crates/litematica-core`) : NBT, lecture/écriture `.litematic`, accès aux blocs, tests. **Fait.**
2. Lire la rustdoc de `sunrise-mod-api` et compléter le tableau ci-dessus.
3. Placements et transformations (rotation, miroir, sous-régions) dans le noyau.
4. Crate du mod natif : manifeste `sunrise-mod.toml`, hooks, premier overlay.
5. Interface et raccourcis.
6. Vérificateur, outils d'édition, impression.
7. Formats d'import supplémentaires (Sponge, vanilla `.nbt`, WorldEdit).

## Licence

Litematica est sous LGPL-3.0. Un port qui reprend sa conception ou son code est une œuvre dérivée : le dépôt est donc en `LGPL-3.0-only` (voir `Cargo.toml`). Le fichier `LICENSE` complet reste à ajouter, et les mentions de l'auteur d'origine (maruohon) à conserver.
