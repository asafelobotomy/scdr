// The Scheduling page's editors (scheduler modes, trials, roles, pressure, profiles,
// rules) offscreen, with the stub org.uq.settings module and a fake ctx:
//   QT_QPA_PLATFORM=offscreen qmltestrunner -import tests/uq/stub -input tests/uq
import QtQuick
import QtTest

Item {
    width: 700
    height: 500

    PageHarness {
        id: h
    }

    TestCase {
        name: "SchedulingEditors"
        when: windowShown

        function load(over) {
            h.fake.calls = [];
            h.arrange(over);
            h.loader.source = "";
            h.loader.source = h.pageUrl;
            verify(h.loader.status === Loader.Ready, "the page loads");
            h.loader.item.ctx = h.fake.ctx;
            tryVerify(() => h.findNamed("rule-0") !== null);
        }

        function settingsWith(over) {
            return { dbus: { "Settings": { value: JSON.stringify(h.settingsDoc(null, over)) } } };
        }

        function test_enable_switch() {
            load();
            const row = h.findNamed("scheduler-enable");
            tryVerify(() => row.value === true);
            h.flip(row, false);
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().sched_ext, { enable: false, default: "devbox", power: { performance: "devbox:throughput" } });
        }

        function test_power_and_gaming_slots() {
            load();
            const perf = h.findNamed("scheduler-performance");
            tryCompare(perf, "currentText", "scx_devbox, Throughput");
            const gaming = h.findNamed("scheduler-gaming");
            tryCompare(gaming, "currentText", "Same as default");
            h.pick(gaming, "scx_devbox, Low latency");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().sched_ext.gaming, "devbox:lowlatency");
            h.fake.calls = [];
            h.pick(perf, "Same as default");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().sched_ext, { enable: true, default: "devbox" });
        }

        function test_running_now_and_why_not() {
            load(settingsWith({ current_scheduler: "devbox", current_mode: "gaming" }));
            tryVerify(() => h.findLabel("Running now: scx_devbox, Gaming.") !== null);
            load(settingsWith({ current_scheduler: "eevdf", current_mode: null,
                                scheduler: Object.assign({}, h.settingsDoc().scheduler, { installed: false }) }));
            tryVerify(() => h.findLabel("Running now: Kernel default. scx_devbox isn't installed: install the scx-devbox package.") !== null);
        }

        function test_try_and_stop() {
            load();
            h.tab("Scheduler");
            const tryGaming = h.findNamed("try-gaming");
            tryVerify(() => tryGaming.enabled);
            tryGaming.clicked();
            tryVerify(() => h.writes().length === 1);
            compare(h.writes()[0].slice(0, 3), ["call", "TryScheduler", ["devbox:gaming"]]);
            h.findNamed("try-auto").clicked();
            tryVerify(() => h.writes().length === 2);
            compare(h.writes()[1][2], ["devbox"]);
            h.findNamed("try-eevdf").clicked();
            tryVerify(() => h.writes().length === 3);
            compare(h.writes()[2][2], ["eevdf"]);
        }

        function test_modes_need_a_kernel_that_runs_them() {
            load(settingsWith({ scheduler: Object.assign({}, h.settingsDoc().scheduler, { supported: false }) }));
            h.tab("Scheduler");
            tryVerify(() => h.findNamed("try-gaming") !== null);
            verify(!h.findNamed("try-gaming").enabled);
            verify(h.findNamed("try-eevdf").enabled);
        }

        function test_trial_banner() {
            load(settingsWith({ trial: { trying: "devbox:gaming", was: "eevdf" } }));
            tryVerify(() => h.findLabel("Trying scx_devbox, Gaming (was Kernel default). It isn't saved; stop the trial to go back.") !== null);
            h.findNamed("trial-stop").clicked();
            tryVerify(() => h.writes().length === 1);
            compare(h.writes()[0].slice(0, 3), ["call", "EndSchedulerTrial", []]);
        }

        function test_role_profiles() {
            load();
            const fg = h.findNamed("role-foreground-default");
            tryCompare(fg, "currentText", "Not set (desktop)");
            const box = h.findNamed("role-game-performance");
            tryCompare(box, "currentText", "Same as default");
            h.pick(box, "background");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().roles, { power: { performance: { game: "background" } } });
            h.fake.calls = [];
            h.pick(fg, "Off");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().roles, { foreground: "" });
        }

        function test_pressure() {
            load();
            h.tab("Roles");
            const high = h.findNamed("pressure-high");
            tryVerify(() => high.check.enabled);
            high.check.checked = true;
            high.check.toggled();
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().pressure, { high: 20 });
            h.fake.calls = [];
            const low = h.findNamed("pressure-low");
            tryVerify(() => low.check.enabled);
            low.chosen(25);
            tryVerify(() => h.findLabel("“Turn off below” has to be lower than “Turn on above”.") !== null);
            compare(h.writes().length, 0);
        }

        function test_kernel_tuning() {
            load();
            h.pick(h.findNamed("preempt-power-saver"), "lazy");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().eevdf, { power: { "power-saver": { preempt: "lazy" } } });
        }

        function test_profile_edit_copies_shipped() {
            load();
            const pick = h.findNamed("profile-pick");
            tryVerify(() => pick.model.length === 3);
            h.pick(pick, "desktop");
            tryVerify(() => h.findLabel("From /usr/share/scdr/scdr.toml") !== null);
            verify(!h.findNamed("profile-remove").visible);
            h.pick(h.findNamed("profile-io"), "be:2");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().profile, { desktop: { nice: -2, io: "be:2" } });
        }

        function test_profile_add_and_delete() {
            const doc = h.settingsDoc(null);
            doc.layer.profile = { mine: { nice: 5 } };
            load({ dbus: { "Settings": { value: JSON.stringify(doc) } } });
            const pick = h.findNamed("profile-pick");
            tryVerify(() => pick.model.length === 4);
            h.pick(pick, "game");
            h.findNamed("profile-name").text = "Bad Name";
            tryVerify(() => !h.findNamed("profile-add").enabled);
            h.findNamed("profile-name").text = "quiet";
            tryVerify(() => h.findNamed("profile-add").enabled);
            h.findNamed("profile-add").clicked();
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().profile, { mine: { nice: 5 }, quiet: { inherit: "game" } });
            h.fake.calls = [];
            h.pick(pick, "mine");
            tryCompare(h.findNamed("profile-remove"), "text", "Delete profile");
            h.findNamed("profile-remove").clicked();
            compare(h.page.confirmDialog.message, "Delete the profile mine?");
            h.page.confirmDialog.accept();
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().profile, undefined);
        }

        function test_rule_editor() {
            load();
            verify(!h.findNamed("up-0").enabled);
            verify(!h.findNamed("down-2").enabled);
            h.findNamed("up-1").clicked();
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().rule.map(r => r.profile), ["game", "desktop", "background"]);
            h.fake.calls = [];
            const field = h.findNamed("value-2-exe");
            tryVerify(() => field.enabled);
            compare(field.text, "/x/*");
            field.text = "/opt/x/*, /usr/bin/x";
            field.editingFinished();
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().rule[2], { profile: "background", exe: ["/opt/x/*", "/usr/bin/x"], name: "x" });
        }

        function test_rule_conditions() {
            load();
            const field = h.findNamed("value-0-name");
            tryVerify(() => field.enabled);
            field.text = " , ";
            field.editingFinished();
            tryVerify(() => h.findLabel("Type at least one value, or remove the condition.") !== null);
            compare(h.writes().length, 0);
            verify(!h.findNamed("drop-0-name").enabled, "the only condition stays");
            h.pick(h.findNamed("field-0-name"), "cmdline");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().rule[0], { profile: "desktop", cmdline: "firefox" });
            h.fake.calls = [];
            h.findNamed("add-condition-1").clicked();
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().rule[1], { profile: "game", name: ["steam*"], exe: "*" });
            h.fake.calls = [];
            h.pick(h.findNamed("rule-profile-1"), "background");
            tryVerify(() => h.writes().length === 1);
            compare(h.sentLayer().rule[1].profile, "background");
        }

        function test_file_rules() {
            load();
            const toggle = h.findNamed("file-rules-toggle");
            verify(h.findLabel("background — name = baloo*") === null);
            toggle.clicked();
            tryVerify(() => h.findLabel("background — name = baloo*") !== null);
            verify(h.findLabel("/usr/share/scdr/scdr.toml") !== null);
        }
    }
}
