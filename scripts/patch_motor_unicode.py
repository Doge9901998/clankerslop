#!/usr/bin/env python3
"""Patch PC + mobile UI for reliable MOTOR 5-tap; wire fonts modules."""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]


def patch_mobile_lib():
    p = ROOT / "rust/tp7-mobile-app/src/lib.rs"
    t = p.read_text()
    if "mod fonts;" not in t:
        t = t.replace("mod audio;\nmod ui;", "mod audio;\nmod fonts;\nmod ui;")
    # install fonts in run_desktop and android_main creation
    if "fonts::install" not in t:
        t = t.replace(
            "Ok(Box::new(ui::MobileApp::new(cc)))",
            "{\n            fonts::install(&cc.egui_ctx);\n            Ok(Box::new(ui::MobileApp::new(cc)))\n        }",
        )
        # only first occurrence for desktop; android uses same pattern
        # force both by replace_all carefully
        t = t.replace(
            "Ok(Box::new(ui::MobileApp::new(cc)))",
            "{\n            fonts::install(&cc.egui_ctx);\n            Ok(Box::new(ui::MobileApp::new(cc)))\n        }",
        )
    p.write_text(t)
    print("lib.rs fonts ok")


def patch_pc_main():
    p = ROOT / "rust/tp7-app/src/main.rs"
    t = p.read_text()
    if "mod fonts;" not in t:
        t = t.replace("mod update;", "mod update;\nmod fonts;")
    if "fonts::install" not in t:
        t = t.replace(
            "Box::new(|cc| Ok(Box::new(ui::App::new(cc))))",
            "Box::new(|cc| {\n        fonts::install(&cc.egui_ctx);\n        Ok(Box::new(ui::App::new(cc)))\n    })",
        )
    p.write_text(t)
    print("main.rs fonts ok")


def patch_mobile_motor():
    p = ROOT / "rust/tp7-mobile-app/src/ui.rs"
    t = p.read_text()
    old = '''        let led = ui.interact(
            Rect::from_center_size(led_c, vec2(led_r * 6.0, led_r * 6.0)),
            ui.id().with("led"),
            Sense::click(),
        );
        if led.clicked() {
            self.dot_taps.retain(|t| t.elapsed().as_millis() < 2200);
            self.dot_taps.push(Instant::now());
            if self.dot_taps.len() >= 5 {
                self.dot_taps.clear();
                self.motor_on = !self.motor_on;
                self.eng.set_tape_stop(self.motor_on);
                self.msg = if self.motor_on {
                    "MOTOR ON — pause winds down".into()
                } else {
                    "MOTOR OFF".into()
                };
            }
        }
        if self.dot_taps.len() == 1 && self.dot_taps[0].elapsed().as_millis() > 350 {
            self.dot_taps.clear();
            let m = self.eng.cycle_wheel();
            self.msg = format!("WHEEL: {:?}", m);
        }'''
    new = '''        // Large hit target; interact last so it wins over nearby widgets.
        let led_hit = Rect::from_center_size(led_c, vec2((led_r * 10.0).max(48.0), (led_r * 10.0).max(48.0)));
        let led = ui.interact(led_hit, ui.id().with("motor_led"), Sense::click());
        if led.clicked() {
            let now = Instant::now();
            self.dot_taps.retain(|t| now.duration_since(*t).as_millis() < 3000);
            self.dot_taps.push(now);
            let n = self.dot_taps.len();
            if n >= 5 {
                self.dot_taps.clear();
                self.motor_on = !self.motor_on;
                self.eng.set_tape_stop(self.motor_on);
                self.msg = if self.motor_on {
                    "MOTOR ON — pause winds down".into()
                } else {
                    "MOTOR OFF".into()
                };
            } else {
                self.msg = format!("MOTOR? {n}/5");
            }
        } else if !self.dot_taps.is_empty() {
            // Single tap → cycle wheel only after a short idle (not on every intermediate tap).
            let oldest = self.dot_taps[0];
            let newest = *self.dot_taps.last().unwrap();
            if self.dot_taps.len() == 1 && newest.elapsed().as_millis() > 450 {
                self.dot_taps.clear();
                let m = self.eng.cycle_wheel();
                self.msg = format!("WHEEL: {:?}", m);
            } else if newest.elapsed().as_millis() > 3000 {
                self.dot_taps.clear();
            }
            let _ = oldest;
        }'''
    if old not in t:
        print("WARN: mobile motor block not found, trying loose replace")
        # fallback: if already patched
        if "MOTOR?" in t:
            print("mobile already has MOTOR? feedback")
            return
        sys.exit("mobile motor block missing")
    p.write_text(t.replace(old, new, 1))
    print("mobile motor ok")


def patch_pc_motor():
    p = ROOT / "rust/tp7-app/src/ui.rs"
    t = p.read_text()
    old = '''        let r = ui.interact(Rect::from_center_size(dot_c, vec2(dr * 4.0, dr * 4.0)), ui.id().with("dot"), Sense::click());
        if r.clicked() {
            self.dot_taps.retain(|t| t.elapsed().as_millis() < 2000);
            self.dot_taps.push(Instant::now());
            if self.dot_taps.len() >= 5 {
                self.dot_taps.clear();
                self.p.toggle_motor_feature();
                self.st.tape_stop = self.p.tape_stop;
                self.mark();
                self.msg = if self.p.tape_stop { "MOTOR ON (tape stop)".into() } else { "MOTOR OFF".into() };
            } else {
                self.p.cycle_wheel_mode();
            }
        }'''
    new = '''        // Generous hit target so 5-tap is easy on trackpads / touch.
        let r = ui.interact(Rect::from_center_size(dot_c, vec2((dr * 8.0).max(36.0), (dr * 8.0).max(36.0))), ui.id().with("motor_dot"), Sense::click());
        if r.clicked() {
            let now = Instant::now();
            self.dot_taps.retain(|t| now.duration_since(*t).as_millis() < 3000);
            self.dot_taps.push(now);
            let n = self.dot_taps.len();
            if n >= 5 {
                self.dot_taps.clear();
                self.p.toggle_motor_feature();
                self.st.tape_stop = self.p.tape_stop;
                self.mark();
                self.msg = if self.p.tape_stop { "MOTOR ON (tape stop)".into() } else { "MOTOR OFF".into() };
            } else {
                self.msg = format!("MOTOR? {n}/5");
            }
        } else if self.dot_taps.len() == 1 && self.dot_taps[0].elapsed().as_millis() > 450 {
            // Idle single tap → cycle wheel mode (deferred so it does not break 5-tap).
            self.dot_taps.clear();
            self.p.cycle_wheel_mode();
        } else if !self.dot_taps.is_empty() {
            if self.dot_taps.last().map(|t| t.elapsed().as_millis() > 3000).unwrap_or(false) {
                self.dot_taps.clear();
            }
        }'''
    if old not in t:
        if "MOTOR?" in t and "motor_dot" in t:
            print("pc motor already patched")
            return
        sys.exit("pc motor block missing")
    p.write_text(t.replace(old, new, 1))
    print("pc motor ok")


def main():
    patch_mobile_lib()
    patch_pc_main()
    patch_mobile_motor()
    patch_pc_motor()
    print("done")


if __name__ == "__main__":
    main()
