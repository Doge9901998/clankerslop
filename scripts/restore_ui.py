#!/usr/bin/env python3
"""Restore rust/tp7-app/src/ui.rs from a known-good commit and wire AUTO-UPDATE download."""
from pathlib import Path
import subprocess
import sys

GOOD = "d9dcdfd6492c258dedfc1238947bb0aba9061b9d"
TARGET = Path("rust/tp7-app/src/ui.rs")


def main() -> None:
    subprocess.check_call(["git", "checkout", GOOD, "--", str(TARGET)])
    ui = TARGET.read_text()

    old = """        while let Ok(r) = self.urx.try_recv() {
            match r {
                Ok(f) => {
                    if self.manual_check {
                        self.msg = match &f {
                            Some(f) => format!("Update available: {}", f.tag),
                            None => "You have the latest version.".into(),
                        };
                    }
                    self.found = f;
                }
                Err(_) => {
                    if self.manual_check {
                        self.msg = "Could not check for updates.".into();
                    }
                }
            }
            self.manual_check = false;
        }"""

    new = """        while let Ok(r) = self.urx.try_recv() {
            match r {
                Ok(f) => {
                    if self.manual_check {
                        self.msg = match &f {
                            Some(f) => format!("Update available: {}", f.tag),
                            None => match update::current_tag() {
                                Some(t) => format!("You have the latest version ({t})."),
                                None => "You have the latest version.".into(),
                            },
                        };
                    }
                    if self.st.auto_update {
                        if let Some(ref found) = f {
                            if found.tag != self.st.last_offered_update {
                                self.msg = format!("Downloading update {}…", found.tag);
                                match update::download_and_open(found) {
                                    Ok(p) => {
                                        self.st.last_offered_update = found.tag.clone();
                                        self.mark();
                                        self.msg = format!(
                                            "Update {} saved — confirm install/replace: {}",
                                            found.tag,
                                            p.display()
                                        );
                                    }
                                    Err(e) => {
                                        self.msg = format!("Update download failed: {e}");
                                    }
                                }
                            }
                        }
                    }
                    self.found = f;
                }
                Err(_) => {
                    if self.manual_check {
                        self.msg = "Could not check for updates.".into();
                    }
                }
            }
            self.manual_check = false;
        }"""

    if old not in ui:
        sys.exit("recv block missing in ui.rs")
    ui = ui.replace(old, new, 1)

    old2 = """                if r.len() > 2 && r[2].clicked() {
                    if let Some(f) = found {
                        update::open_url(&f.url);
                    }
                }"""

    new2 = """                if r.len() > 2 && r[2].clicked() {
                    if let Some(f) = found {
                        self.msg = format!("Downloading update {}…", f.tag);
                        match update::download_and_open(&f) {
                            Ok(p) => {
                                self.st.last_offered_update = f.tag.clone();
                                self.mark();
                                self.msg = format!("Update {} ready: {}", f.tag, p.display());
                            }
                            Err(e) => {
                                update::open_url(&f.url);
                                self.msg = format!("Opened download page ({e})");
                            }
                        }
                    }
                }"""

    if old2 not in ui:
        sys.exit("btn block missing in ui.rs")
    ui = ui.replace(old2, new2, 1)

    TARGET.write_text(ui)
    print("patched ok", len(ui))


if __name__ == "__main__":
    main()
