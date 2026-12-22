import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import App from "./App";
import "./index.css";

const container = document.getElementById("root");
if (!container) {
  throw new Error("RecoverX root element was not found");
}

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>
);
