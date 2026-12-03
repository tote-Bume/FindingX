# FindingX TypeScript WebUI

The TypeScript sources are migrated in two layers:

- `src/ui.ts`: shared UI runtime and `window.FX` API.
- `src/app.ts`: dashboard, configuration, app profiles, logs, and page boot.
- `src/bridge.ts` and `src/strategy.ts`: typed bridge and strategy contracts used by
  the migration smoke tests and future module extraction.

## Build and test

From `typescript/findingx-webui`:

```powershell
npm run build:local
npm test
npm run build:migration
npm run pack:migration
```

`build:migration` compiles the migration sources and copies the existing HTML/CSS
assets into `staging/`, replacing only `ui.js` and adding `app.js` after it. The
production `findingx/webroot/` is intentionally unchanged by this command.

`pack:migration` creates `FindingX-WebUI-0.0.11-11.zip` from the staged assets.
The normal `build/pack_webui.py` command now packages the promoted production
WebUI by default. Passing `--webroot` remains available for isolated review.

The staged page is the review point before replacing the production WebUI. It keeps
the original backend bridge behavior, including support for KernelSU, APatch, MMRL,
WebUI-X, and the asynchronous Android bridge.
