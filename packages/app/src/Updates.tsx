// "Check for updates" in the desktop app's settings. Nothing is asked of the network until
// the button is pressed.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

interface Available {
  version: string;
  notes: string | null;
}

export function Updates() {
  const [info, setInfo] = useState<{ current: string; supported: boolean } | null>(null);
  const [found, setFound] = useState<Available | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");

  useEffect(() => {
    invoke<{ current: string; supported: boolean }>("update_info").then(setInfo, () => {});
  }, []);
  if (!info) return null;

  const run = async (saying: string, work: () => Promise<void>) => {
    setBusy(true);
    setNote(saying);
    try {
      await work();
    } catch (e) {
      setNote(`Not possible: ${String(e)}`);
    }
    setBusy(false);
  };
  const check = () =>
    run("Checking…", async () => {
      const a = await invoke<Available | null>("update_check");
      setFound(a);
      setNote(a ? `Version ${a.version} is available.` : "This is the newest version.");
    });
  const install = (version: string) => run("Downloading. SpeedyCharts restarts when it is done.", () => invoke("update_install", { version }));

  return (
    <fieldset>
      <legend>Updates</legend>
      <p className="opt-note">
        SpeedyCharts {info.current}. {info.supported ? "" : "This build does not update itself: get new versions from the project's releases page."}
      </p>
      {info.supported && (
        <button disabled={busy} onClick={check}>
          Check for updates
        </button>
      )}
      {found && (
        <button disabled={busy} onClick={() => install(found.version)}>
          Install {found.version} and restart
        </button>
      )}
      <p className="opt-note" role="status">
        {note}
      </p>
      {found?.notes && <pre className="opt-note">{found.notes}</pre>}
    </fieldset>
  );
}
