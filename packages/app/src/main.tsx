import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { Bench } from "./Bench";
import "./styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
createRoot(root).render(
  <StrictMode>
    {new URLSearchParams(location.search).has("bench") ? <Bench /> : <App />}
  </StrictMode>,
);
