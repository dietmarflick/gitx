# Vendor Libraries

All external JavaScript and CSS dependencies for the GitX web UI are bundled locally in this directory and embedded into the binary via `include_str!` — **no CDN references are used at runtime**.

## Bundled Files

- `marked.min.js` — Markdown parser (`marked`, copied from ExoDeck).
- `highlight.min.js` — Syntax highlighting (`highlight.js`, copied from ExoDeck).
- `highlight-github-dark.css` — Highlight.js stylesheet (GitHub Dark theme, copied from ExoDeck).
- `mermaid.min.js` — Diagram renderer (`mermaid`, copied from ExoDeck).
- `bpmn-navigated-viewer.production.min.js` — Read-only BPMN 2.0 viewer with pan/zoom (`bpmn-js@18.28.0`, viewer-only build).
- `diagram-js.css` — `bpmn-js` / `diagram-js` canvas stylesheet.
- `bpmn-js.css` — `bpmn-js` viewer stylesheet.

## Updating

```powershell
# marked, highlight.js, mermaid (keep in sync with ExoDeck or update directly)
Invoke-WebRequest -Uri "https://cdn.jsdelivr.net/npm/marked@18.0.5/lib/marked.umd.js" -OutFile "web\vendor\marked.min.js"
Invoke-WebRequest -Uri "https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.11.1/highlight.min.js" -OutFile "web\vendor\highlight.min.js"
Invoke-WebRequest -Uri "https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.11.1/styles/github-dark.min.css" -OutFile "web\vendor\highlight-github-dark.css"
Invoke-WebRequest -Uri "https://cdn.jsdelivr.net/npm/mermaid@11.16.0/dist/mermaid.min.js" -OutFile "web\vendor\mermaid.min.js"

# bpmn-js viewer-only bundle (no modeler, no bpmn-font)
Invoke-WebRequest -Uri "https://cdn.jsdelivr.net/npm/bpmn-js@18.28.0/dist/bpmn-navigated-viewer.production.min.js" -OutFile "web\vendor\bpmn-navigated-viewer.production.min.js"
Invoke-WebRequest -Uri "https://cdn.jsdelivr.net/npm/bpmn-js@18.28.0/dist/assets/diagram-js.css" -OutFile "web\vendor\diagram-js.css"
Invoke-WebRequest -Uri "https://cdn.jsdelivr.net/npm/bpmn-js@18.28.0/dist/assets/bpmn-js.css" -OutFile "web\vendor\bpmn-js.css"
```
