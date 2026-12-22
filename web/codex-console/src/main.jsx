import React from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.jsx";
import { SiteBrandProvider } from "./site-brand.jsx";
import "@miy/site-brand/brand.css";
import "./style.css";
import "./Review.css";

createRoot(document.getElementById("root")).render(
  <SiteBrandProvider>
    <App />
  </SiteBrandProvider>,
);
