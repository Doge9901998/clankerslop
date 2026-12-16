#!/usr/bin/env python3
"""Restore player.rs and make lever/scratch work while paused."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PLAYER = ROOT / "rust/tp7-core/src/player.rs"
GOOD = "34634fb9b41f6f4aacf8a1bce7cc170bf4f72ce6"


def main() -> None:
    subprocess.check_call(
        ["git", "show", f"{GOOD}:rust/tp7-core/src/player.rs"],
        stdout=open(PLAYER, "w"),
        cwd=ROOT,
    )
    t = PLAYER.read_text()
    if len(t) < 10000:
        sys.exit(f"restored player.rs too small: {len(t)}")

    if "shuttle_from_pause" not in t:
        old = "pub tape_stop: bool,\n    pub want_load: Option<usize>,"
        new = (
            "pub tape_stop: bool,\n"
            "    /// Lever/scratch temporarily forced transport while paused.\n"
            "    shuttle_from_pause: bool,\n"
            "    pub want_load: Option<usize>,"
        )
        if old not in t:
            sys.exit("field insert missing")
        t = t.replace(old, new, 1)

        if "tape_stop: false," not in t:
            sys.exit("init missing")
        t = t.replace(
            "tape_stop: false,",
            "tape_stop: false,\n            shuttle_from_pause: false,",
            1,
        )

        old = """        if self.has_audio {
            if self.scr {
                let mut e = self.e();
                e.scratching = true;
                e.ov = Some(self.wheel_v * 0.5);
            }
            if self.lever.abs() > 0.06 {
                let lp = self.lever;
                let r = if lp < 0.0 {
                    self.speed() * 2f64.powf(-lp * 4.0)
                } else {
                    -2f64.powf(lp * 4.0)
                };
                self.e().ov = Some(r);
            } else if !self.scr {
                self.e().ov = None;
                self.e().scratching = false;
            }
        }"""
        new = """        if self.has_audio {
            let shuttle = self.scr || self.lever.abs() > 0.06;
            if shuttle {
                // Lever / scratch must drive the engine even while paused.
                if !self.e().on {
                    self.shuttle_from_pause = true;
                }
                self.e().on = true;
            } else if self.shuttle_from_pause {
                // Restore paused state when shuttle ends.
                self.e().on = false;
                self.shuttle_from_pause = false;
            }
            if self.scr {
                let mut e = self.e();
                e.scratching = true;
                e.ov = Some(self.wheel_v * 0.5);
            }
            if self.lever.abs() > 0.06 {
                let lp = self.lever;
                let r = if lp < 0.0 {
                    self.speed() * 2f64.powf(-lp * 4.0)
                } else {
                    -2f64.powf(lp * 4.0)
                };
                self.e().ov = Some(r);
            } else if !self.scr {
                self.e().ov = None;
                self.e().scratching = false;
            }
        }"""
        if old not in t:
            sys.exit("tick block missing")
        t = t.replace(old, new, 1)

        old_p = """    pub fn pause(&mut self) {
        self.motor = None;
        let mut e = self.e();
        e.on = false;
        e.mm = 1.0;
    }"""
        new_p = """    pub fn pause(&mut self) {
        self.motor = None;
        self.shuttle_from_pause = false;
        let mut e = self.e();
        e.on = false;
        e.mm = 1.0;
    }"""
        if old_p not in t:
            sys.exit("pause missing")
        t = t.replace(old_p, new_p, 1)

        PLAYER.write_text(t)
        print("patched player.rs", len(t))
    else:
        print("already patched")

    # Drop unused tp7-core dep from mobile (warning noise)
    mt = ROOT / "rust/tp7-mobile/Cargo.toml"
    if mt.exists():
        text = mt.read_text()
        if "tp7-core" in text:
            lines = [ln for ln in text.splitlines() if "tp7-core" not in ln]
            mt.write_text("\n".join(lines) + "\n")
            print("removed unused tp7-core dep")


if __name__ == "__main__":
    main()
