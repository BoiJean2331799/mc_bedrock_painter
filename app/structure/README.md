# Structure editor

The structure editor window (`app/structure.html`, opened from **Structure editor…** in the
Structures panel). It is a copy of the stand-alone structure editor and structure converter:

- `structure-editor/core`: reading and writing `.mcstructure` and Java `.nbt`, the block table.
- `structure-editor/renderer/src`: resource pack textures and the 3D view.
- `structure-editor/editor`: the editor page (`web/`) and its logic (`src/`).
- `structure-converter/src`: Java `.nbt` to and from Bedrock.

Changes from the stand-alone copy: `core/data.ts` only reads the tables that
`editor/web/boot-data.ts` unpacks (no Node fallback), saving goes through the app's save
dialog, the page has a **Use on the map** button, and the web fonts are left out (the app
works offline). `npm run build` type-checks this folder with its own `tsconfig.json`.

## Data sources

`structure-editor/editor/web/web-data.json.gz` packs the block and item tables built by the
stand-alone converter from:

- [GeyserMC mappings](https://github.com/GeyserMC/mappings) (block and item tables), MIT licence.
- [pmmp/BedrockBlockUpgradeSchema](https://github.com/pmmp/BedrockBlockUpgradeSchema) (old block
  names and states to new ones), CC0.
- Generated Minecraft data from [misode/mcmeta](https://github.com/misode/mcmeta) (Java block
  entities).

No Mojang textures are included. In the app, **Download textures** fetches the vanilla pack's
`blocks.json`, `terrain_texture.json` and block pictures from Mojang's bedrock-samples
repository on GitHub when the user asks (`src-tauri/src/textures.rs`), and the editor
remembers them; the user can also pick their own copy of the pack.
