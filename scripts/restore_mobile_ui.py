#!/usr/bin/env python3
from pathlib import Path
import subprocess
import sys

# Last known good mobile ui before stub
GOOD = "47639c05b631f44a5826c97e04aaf74097fbda37"
TARGET = Path("rust/tp7-mobile-app/src/ui.rs")

def main():
    subprocess.check_call(["git", "checkout", GOOD, "--", str(TARGET)])
    ui = TARGET.read_text()

    ui = ui.replace("self.eng.toggle()", "self.eng.toggle(false)")

    old_tp = """    fn toggle_play(&mut self) {
        self.ensure_audio();
        if self.cur.is_none() {
            if !self.tracks.is_empty() {
                let p = self.tracks[0].clone();
                self.load(p);
                return;
            }
            self.open_picker();
            return;
        }
        if self.motor_on {
            if self.eng.is_playing() {
                self.motor_target = 0.0;
            } else {
                self.eng.set_motor(0.0);
                self.motor_anim = 0.0;
                self.motor_target = 1.0;
                self.eng.play();
            }
        } else {
            self.eng.toggle(false);
        }
        if !self.eng.is_playing() && self.motor_target <= 0.01 {
            self.last_pause = Some(Instant::now());
        } else {
            self.last_pause = None;
            self.released = false;
        }
    }"""
    new_tp = """    fn toggle_play(&mut self) {
        self.ensure_audio();
        if self.cur.is_none() {
            if !self.tracks.is_empty() {
                let p = self.tracks[0].clone();
                self.load(p);
                return;
            }
            self.open_picker();
            return;
        }
        self.eng.set_tape_stop(self.motor_on);
        self.eng.toggle(false);
        if !self.eng.is_playing() {
            self.last_pause = Some(Instant::now());
        } else {
            self.last_pause = None;
            self.released = false;
        }
    }"""
    if old_tp not in ui:
        # try without prior toggle(false) replace double
        sys.exit("toggle_play block missing")
    ui = ui.replace(old_tp, new_tp)

    old_tm = """    fn tick_motor(&mut self, dt: f64) {
        let k = if self.motor_target < self.motor_anim {
            1.8
        } else {
            2.4
        };
        let d = self.motor_target - self.motor_anim;
        if d.abs() > 0.001 {
            self.motor_anim += d * (1.0 - (-k * dt).exp()).min(1.0);
            self.eng.set_motor(self.motor_anim);
            if self.motor_target <= 0.0 && self.motor_anim < 0.02 {
                self.motor_anim = 0.0;
                self.eng.set_motor(0.0);
                self.eng.pause();
                self.last_pause = Some(Instant::now());
            }
        }
    }"""
    new_tm = """    fn tick_motor(&mut self, dt: f64) {
        self.eng.set_tape_stop(self.motor_on);
        self.eng.tick_motor(dt);
        if !self.eng.is_playing() && self.last_pause.is_none() {
            self.last_pause = Some(Instant::now());
        }
    }"""
    if old_tm not in ui:
        sys.exit("tick_motor block missing")
    ui = ui.replace(old_tm, new_tm)

    ui = ui.replace(
        """                        self.motor_on = !self.motor_on;
                        self.msg = if self.motor_on {
                            "MOTOR ON".into()
                        } else {
                            "MOTOR OFF".into()
                        };
                        if !self.motor_on {
                            self.motor_target = 1.0;
                            self.motor_anim = 1.0;
                            self.eng.set_motor(1.0);
                        }""",
        """                        self.motor_on = !self.motor_on;
                        self.eng.set_tape_stop(self.motor_on);
                        self.msg = if self.motor_on {
                            "MOTOR ON — pause winds down".into()
                        } else {
                            "MOTOR OFF".into()
                        };""",
    )

    ui = ui.replace("Duration::from_secs(8)", "Duration::from_secs(2)")
    ui = ui.replace("Duration::from_secs(5)", "Duration::from_secs(2)")

    old_btns = """                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("SLOW"))
                                .clicked()
                            {
                                self.eng.set_speed((self.eng.speed() / 1.122).max(0.25));
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("FAST"))
                                .clicked()
                            {
                                self.eng.set_speed((self.eng.speed() * 1.122).min(4.0));
                            }
                            if ui
                                .add_sized(
                                    [56.0, 32.0],
                                    egui::Button::new(if self.show_list {
                                        "HIDE"
                                    } else {
                                        "LIST"
                                    }),
                                )
                                .clicked()
                            {
                                self.show_list = !self.show_list;
                            }"""
    new_btns = """                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("SLOW"))
                                .clicked()
                            {
                                self.eng.nudge_speed_semis(-1.0);
                                self.msg = format!("SPEED {:.2}x", self.eng.speed());
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("FAST"))
                                .clicked()
                            {
                                self.eng.nudge_speed_semis(1.0);
                                self.msg = format!("SPEED {:.2}x", self.eng.speed());
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("LOOP"))
                                .clicked()
                            {
                                let m = self.eng.cycle_loop();
                                self.msg = match m {
                                    tp7_mobile::LoopMode::Off => "LOOP OFF".into(),
                                    tp7_mobile::LoopMode::All => "LOOP ALL".into(),
                                    tp7_mobile::LoopMode::One => "LOOP ONE".into(),
                                };
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("CUE"))
                                .clicked()
                            {
                                self.eng.add_cue();
                                self.msg = format!("CUE {}", self.eng.cues().len());
                            }
                            if ui
                                .add_sized(
                                    [56.0, 32.0],
                                    egui::Button::new(if self.show_list {
                                        "HIDE"
                                    } else {
                                        "LIST"
                                    }),
                                )
                                .clicked()
                            {
                                self.show_list = !self.show_list;
                            }"""
    if old_btns not in ui:
        sys.exit("button block missing")
    ui = ui.replace(old_btns, new_btns)

    TARGET.write_text(ui)
    print("mobile ui restored+patched", len(ui))

if __name__ == "__main__":
    main()
