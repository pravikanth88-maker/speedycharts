// The widget builder: choose, look, copy the code.
const TAGS = {
  "fc-chart": ["symbol", "interval", "chart-style", "indicators", "analysis", "data-src"],
  "fc-mini-chart": ["symbol", "range", "data-src"],
  "fc-overview": ["symbol", "range", "data-src"],
  "fc-ticker": ["symbols", "data-src"],
  "fc-ticker-tape": ["symbols", "data-src"],
  "fc-market-table": ["symbols", "data-src"],
  "fc-heatmap": ["symbols", "data-src"],
};
const SCRIPT = '<script type="module" src="https://cdn.jsdelivr.net/npm/@speedycharts/widgets/dist/widgets.js"></script>';
const DEFAULTS = { up: "#087a6e", down: "#c82d2d", "chart-style": "candles" };

const form = document.getElementById("form");
const preview = document.getElementById("preview");
const code = document.getElementById("code");
form.elements.tag.append(...Object.keys(TAGS).map((t) => new Option(t)));

function update() {
  const tag = form.elements.tag.value;
  const names = TAGS[tag];
  for (const l of form.querySelectorAll("[data-for]")) l.hidden = !names.includes(l.dataset.for);
  const el = document.createElement(tag);
  for (const n of [...names, "theme"]) {
    const v = form.elements[n].value.trim();
    if (v && v !== DEFAULTS[n]) el.setAttribute(n, v);
  }
  // The full chart has its theme's colours; the light widgets take the page's.
  const colors = tag === "fc-chart" ? [] : ["up", "down"].filter((c) => form.elements[c].value !== DEFAULTS[c]);
  for (const c of colors) el.style.setProperty(`--fc-${c}-color`, form.elements[c].value);
  // `outerHTML` escapes what was typed.
  code.value = `${SCRIPT}\n${el.outerHTML}`;
  preview.replaceChildren(el);
}

form.addEventListener("change", update);
form.addEventListener("submit", (e) => e.preventDefault());
document.getElementById("copy").addEventListener("click", async (e) => {
  await navigator.clipboard.writeText(code.value);
  e.target.textContent = "Copied";
  setTimeout(() => (e.target.textContent = "Copy the code"), 1500);
});
update();
