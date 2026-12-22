import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";
import Editor from "./Editor"
import UpdateChecker from "./components/UpdateChecker"
import { AlertProvider } from "./components/Notice"
import DocumentFontsPrompt from "./components/DocumentFontsPrompt"


function App() {
  // Tell the splash window when the app is ready
  useEffect(() => {
    invoke("main_window_ready").catch(() => {});
  }, []);

  return (
    <AlertProvider>
      <main className="container">
        <UpdateChecker />
        <Editor/>
      </main>
      <DocumentFontsPrompt />
    </AlertProvider>
  );
}

export default App;
