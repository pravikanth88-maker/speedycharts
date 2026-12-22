// @speedycharts/widgets: market widgets as Web Components. See docs/WIDGETS.md.
import { FcHeatmap, FcMarketTable } from "./board";
import { FcChart } from "./chart";
import { FcMiniChart, FcOverview, FcTicker, FcTickerTape } from "./light";

export { registerProvider, type Bar, type BarRequest, type BarSeries, type DataProvider, type DataState, type Quote, type Unsubscribe } from "./provider";

const TAGS = {
  "fc-ticker": FcTicker,
  "fc-ticker-tape": FcTickerTape,
  "fc-mini-chart": FcMiniChart,
  "fc-overview": FcOverview,
  "fc-market-table": FcMarketTable,
  "fc-heatmap": FcHeatmap,
  "fc-chart": FcChart,
};

if (globalThis.customElements) {
  // Loaded twice on one page: the first copy stays.
  for (const [tag, type] of Object.entries(TAGS)) if (!customElements.get(tag)) customElements.define(tag, type);
}
