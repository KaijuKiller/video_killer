// Draw each .ans file (terminal output from src/snapshot.rs) with xterm.js
// and save a PNG of the terminal. Used by make.sh.
const { chromium } = require("playwright");
const fs = require("fs"), path = require("path");
const [ansDir, outDir, scale] = process.argv.slice(2);
(async () => {
  const b = await chromium.launch();
  const p = await b.newPage({ viewport: { width: 2000, height: 1400 }, deviceScaleFactor: Number(scale || 2) });
  const xtermJs = fs.readFileSync(require.resolve("@xterm/xterm/lib/xterm.js"), "utf8");
  const xtermCss = fs.readFileSync(require.resolve("@xterm/xterm/css/xterm.css"), "utf8");
  for (const f of fs.readdirSync(ansDir).filter((f) => f.endsWith(".ans"))) {
    const data = fs.readFileSync(path.join(ansDir, f), "utf8");
    const rows = data.split("\r\n").length;
    const cols = f.startsWith("theme-") ? 100 : 120;
    await p.setContent(`<!doctype html><style>${xtermCss} body{margin:0;background:#000} #t{display:inline-block;padding:0}</style><div id=t></div>`);
    await p.addScriptTag({ content: xtermJs });
    await p.evaluate(async ({ data, rows, cols }) => {
      const term = new Terminal({ cols, rows, fontFamily: "'JetBrains Mono', 'DejaVu Sans Mono', monospace", fontSize: 14,
        lineHeight: 1.0, customGlyphs: true, allowTransparency: false, cursorStyle: "bar", cursorInactiveStyle: "none",
        theme: { background: "#000000", cursor: "#00000000" } });
      term.open(document.getElementById("t"));
      await document.fonts.ready;
      await new Promise((r) => term.write("\x1b[?25l" + data, r));
    }, { data, rows, cols });
    await p.waitForTimeout(300);
    const el = await p.$(".xterm-screen");
    await el.screenshot({ path: path.join(outDir, f.replace(".ans", ".png")) });
  }
  await b.close();
})();
