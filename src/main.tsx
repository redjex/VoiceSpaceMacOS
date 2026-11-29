import { getCurrentWindow } from "@tauri-apps/api/window";
import { createRoot } from "react-dom/client";
import { Overlay, Root } from "./App";
import "./styles.css";

createRoot(document.getElementById("root")!).render(getCurrentWindow().label === "overlay" ? <Overlay /> : <Root />);
