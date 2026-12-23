// Entry point for the blueprints page. What the page is for is in App.tsx's header.

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App.js";
import "../ui/base.css";
import "../ui/inspector.css";
import "../ui/data-table.css";
import "./style.css";

const root = document.getElementById("root");
if (!root) throw new Error("blueprints: index.html has no #root to mount into");

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
