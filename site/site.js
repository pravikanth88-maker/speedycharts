// A chart zooms with the wheel, which would stop a visitor who only scrolls down the page.
// So the wheel moves the page until the chart is clicked, and again once the pointer leaves.
for (const el of document.querySelectorAll("fc-chart")) {
  let active = false;
  el.addEventListener("pointerdown", () => (active = true));
  el.addEventListener("pointerleave", () => (active = false));
  el.addEventListener("wheel", (e) => active || e.stopPropagation(), { capture: true });
}

// The controls above the first chart set the attributes of its tag.
const form = document.getElementById("controls");
if (form) {
  const chart = document.getElementById("live");
  const apply = () => {
    const data = new FormData(form);
    for (const name of ["symbol", "interval", "chart-style"]) chart.setAttribute(name, data.get(name));
    chart.setAttribute("indicators", data.getAll("indicators").join(","));
  };
  form.addEventListener("change", apply);
  form.addEventListener("submit", (e) => e.preventDefault());
  apply(); // the browser may have kept the visitor's choices from before a reload
}
