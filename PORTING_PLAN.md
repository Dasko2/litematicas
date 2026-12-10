# Litematica pour Sunrise : plan de portage

Objectif : reproduire Litematica (maruohon/litematica) pour Sunrise, avec la parité maximale des fonctions. Inventaire des fonctions de Litematica : voir `FEATURES.md`.

## Ce que Sunrise offre aux mods natifs (vérifié dans `sunrise-org/sunrise`, 2026-12-08)

Les mods Java (Fabric/Forge/NeoForge) ne tournent pas sur Sunrise : un mod natif est un crate Rust qui utilise `sunrise-mod-api`, livré en `.smod`. L'API est marquée expérimentale. Les contrats détaillés sont dans la rustdoc de `crates/sunrise-mod-vocab/src/`.

| Besoin de Litematica | API Sunrise trouvée dans le code | Source |
|---|---|---|
| Écrans propres au mod | `ClientHost::mod_screen_open(mod_id)`, réponse `ScreenOpening::ModScreen` au hook `screen_opening` | `host/screens.rs`, `hooks/screen_opening.rs` |
| Boutons, champs de texte, widgets sur mesure | `ScreenWidgets::add_widget`, types `Button`, `TextField`, trait `ScreenWidget` | `client/widgets.rs` |
| Raccourcis configurables | `Registrar::register_key_mapping` (dans Contrôles), `is_down`, `consume_click`, `set_binding` | `docs/modding/src/how-to/client/input.md` |
| Info HUD, liste de matériaux à l'écran | `Hooks::register_gui_layers`, `DrawContext` (`fill`, `text`, `sprite`, `item_stack`) | `how-to/client/hud-drawing.md` |
| Contours, boîtes de sélection, surcouches du vérificateur | `submit_custom_geometry` + `WorldDrawContext::lines` / `quads` | `hooks/submit_custom_geometry.rs`, `host/draw.rs` |
| Rendu fantôme du schéma | `WorldDrawContext::draw_instance_group` / `draw_model_instances`, pipelines de rendu personnalisés (shaders GLSL), `ClientHost::set_block_extra_models` | `how-to/client/model-drawing.md`, `render-pipelines.md` |
| Masquer le terrain réel (couches) | `section_visibility`, `block_render_visibility` | `how-to/client/section-visibility.md` |
| Suivre les changements de blocs côté client | `client_block_changed`, `client_chunk_load` / `client_chunk_unload` | doc de référence des hooks |
| Commandes et chat | hook `command`, `client_chat`, services de commandes | doc de référence des hooks |
| Pick block, visée | `client_pick`, `client_attack_target`, touches vanilla simulables (`VanillaKeyMappingRef`) | `how-to/client/input.md` |
| Outils d'édition (coller, remplir, déplacer, supprimer) | `LevelRef::edit_blocks` / `place_block` en solo ou serveur local ; Easy Place ou commandes en multijoueur distant | `how-to/world/placing-a-block.md`, `bulk-block-edits.md` |
| Fichiers de schémas, configuration | Rust standard (`std::fs`) sous `config_dir()` | `how-to/mod-settings.md` |

## Points vérifiés dans le code de Sunrise

- **Lecture de blocs côté client : confirmé.** `LevelRef::block_state(host, pos)` (`level_block_state`) lit l'état envoyé par le serveur pour tout chunk déjà reçu, sans jamais en charger un ; `None` si le chunk n'est pas chargé. C'est exactement ce que demande le vérificateur (`WorldView::block_at` / `is_chunk_loaded`). Les hooks `client_chunk_load/unload` et `client_block_changed` permettent de le tenir à jour.
- **Écriture de blocs : serveur uniquement.** `set_block`, `place_block` et `edit_blocks` répondent `Unavailable` sur un client. Collage, remplissage et suppression ne marchent donc qu'en solo ou sur un monde local (serveur intégré). Sur un serveur distant il reste le mode « Easy Place » (poser de vrais blocs avec le joueur) ou des commandes (`/setblock`) pour un opérateur.
- **Fichiers : confirmé.** `std::fs` sous `Host::config_dir()` / `ClientSetupContext::config_dir()`.
- **Toujours non vérifié :** performance du rendu fantôme sur de grands schémas, et compilation d'un mod natif ici (l'outil `cargo sunrise-mod` n'est pas installé dans cet environnement).

## Étapes

1. **Noyau du format** (`crates/litematica-core`) : NBT, lecture/écriture `.litematic`, accès aux blocs, tests. **Fait.**
2. Noyau : placements (position, rotation, miroir), sous-régions, grille, liste de matériaux, vérificateur (comparaison schéma/monde), autres formats (Sponge, vanilla `.nbt`, Schematica).
3. Crate du mod natif (`cargo sunrise-mod new litematica --template native`) : manifeste `sunrise-mod.toml`, hooks, premier overlay (contours de placement).
4. Rendu fantôme du schéma et overlays de différences.
5. Écrans, widgets et raccourcis (équivalent des briques malilib utilisées par Litematica).
6. Outils d'édition, collage, impression (Easy Place).

## Licence

Litematica est sous LGPL-3.0. Un port qui reprend sa conception ou son code est une œuvre dérivée : le dépôt est donc en `LGPL-3.0-only` (voir `Cargo.toml`). Le fichier `LICENSE` complet reste à ajouter, et les mentions de l'auteur d'origine (maruohon) sont à conserver.

## État du crate natif (non compilé contre le SDK)

Le dossier du dépôt est désormais la racine du mod : `sunrise-mod.toml`, `Cargo.toml` (dépend du SDK dans `.sunrise/sdk/` et de `crates/litematica-core`), `src/lib.rs`, `src/state.rs`. Il contient les commandes client `/litematica load <nom>`, `list`, `clear` (schémas lus dans `config/litematica/schematics/`) et le tracé des contours des sous-régions via `submit_custom_geometry`.

Ce code a été écrit d'après la documentation et les sources de Sunrise, mais **n'a pas été compilé** : l'outil `cargo sunrise-mod` n'est pas disponible ici. Les noms exacts (`Answered::new`, `chat_line`, `WorldRenderView`…) sont à confirmer par `cargo sunrise-mod check`. Le champ `[native] sunrise` du manifeste contient le commit des sources lues ; à remplacer par `cargo sunrise-mod pin`.

### Rendu fantôme (écrit, non compilé)

`litematica-core::ghost::build_batches` regroupe les blocs d'un placement par état ; le mod résout chaque état en `ModelRef` (`RenderAssets::block_state_model`) au chargement et après `client_resources_reloaded`, puis dessine chaque lot avec `draw_model_instances` (couleur ARGB `0x99FFFFFF` pour la transparence). Limites connues : pas de suppression des faces cachées (`hidden_faces`), pas de filtrage par distance ni de calques, et le coût d'un grand schéma est inconnu.

### Vérificateur en jeu (écrit, non compilé)

`/litematica verify start|stop|status` : à chaque `client_tick_post`, le noyau lit le monde client (`level_block_state` via un adaptateur `WorldView`) et classe les blocs ; les 1000 positions erronées les plus proches de la caméra (manquant bleu, mauvais bloc rouge, mauvais état orange) sont entourées. Le test « chunk chargé » sonde y = 0 puisque `chunk_loaded` est réservé au serveur. Signatures des hooks `client_tick_post` / `client_level_load` supposées d'après les déclarations du vocabulaire, à confirmer au `check`.

### Autres formats (fait, testé)

`litematica-core::formats` lit la structure vanilla (`.nbt`) et Sponge v2/v3 (`.schem`) et les convertit en `Litematic` à une région ; `/litematica load` essaie `.litematic`, `.schem` puis `.nbt`. Non fait : format Schematica (`.schematic`, anciens identifiants numériques, demande une table de conversion) et écriture Sponge/vanilla.

### Sélection, capture et options (fait côté noyau ; branchement non compilé)

`selection` : `AreaSelection` (mode simple ou expert, boîtes nommées, origine, déplacement) et `capture` d'un schéma depuis le monde (position des régions relative à l'origine ; tile entities et entités non capturées, un client n'en reçoit pas les données complètes). `config` : options `clé=valeur` dans `config/litematica/litematica.cfg`. Commandes du mod : `/litematica pos1`, `pos2`, `capture <nom>`. Les écrans, raccourcis clavier et menus de configuration de malilib ne sont pas portés.

### Collage par commandes (fait côté noyau ; branchement non compilé)

Comme dans le Litematica d'origine, le collage ne dépend pas du solo : sur un serveur distant il passe par des commandes. `litematica-core::paste` planifie des `/setblock` et des `/fill` (blocs identiques consécutifs en X regroupés) ; le mod les envoie par `ClientHost::send_chat` à raison de `paste_commands_per_tick` (4 par défaut). Il faut les droits d'opérateur. Les noms de blocs ou propriétés contenant des caractères hors `[A-Za-z0-9_:.-]` sont écartés pour qu'un schéma ne puisse pas injecter d'autres commandes. Non fait : données NBT des tile entities, ordre de pose pour les blocs qui dépendent d'un support, collage direct par `edit_blocks` en solo. Commandes : `/litematica paste`, `paste all` (écrase aussi avec de l'air), `paste cancel`.
