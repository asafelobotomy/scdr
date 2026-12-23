// Schedulers: whether scdr runs its own scheduler, scx_uQ, and in which
// mode (by default, while gaming, per power profile), EEVDF's knobs, and the
// modes with a trial run of each.

import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCM

KCM.SimpleKCM {
    id: page

    property SettingsStore store: SettingsStore {}
    property bool unsavedChanges: store.dirty

    function saveConfig() {
        store.save();
    }

    readonly property var uq: (store.revision, store.info.scheduler || { modes: [] })
    readonly property var profiles: store.info.power_profiles || []
    readonly property var modeNames: ["auto", "desktop", "gaming", "throughput", "powersave", "lowlatency"]

    function modeLabel(m) {
        const found = (uq.modes || []).find(x => x.name === m);
        return found ? found.label : m;
    }

    function schedLabel(v) {
        if (v === undefined || v === null || v === "eevdf") {
            return i18n("Kernel default (EEVDF)");
        }
        const bare = v.startsWith("scx_") ? v.slice(4) : v;
        const [name, mode] = bare.split(":");
        if (name !== "uq") {
            return i18n("%1 (no longer used)", bare);
        }
        return i18n("scx_uQ, %1", modeLabel(mode || "auto"));
    }

    function modeValue(m) {
        return m === "auto" ? "uq" : "uq:" + m;
    }

    function schedChoices(fallback) {
        const out = [{ text: i18n("Not set (%1)", schedLabel(fallback === undefined ? "uq" : fallback)), value: null }];
        for (const m of modeNames) {
            out.push({ text: schedLabel(modeValue(m)), value: modeValue(m) });
        }
        out.push({ text: schedLabel("eevdf"), value: "eevdf" });
        return out;
    }

    function withCurrent(choices, v) {
        if (v !== undefined && v !== null && !choices.some(c => c.value === v)) {
            choices.push({ text: schedLabel(v), value: v });
        }
        return choices;
    }

    readonly property var preemptChoices: [
        { text: i18n("Not set"), value: null },
        { text: i18n("none"), value: "none" },
        { text: i18n("voluntary"), value: "voluntary" },
        { text: i18n("full"), value: "full" },
        { text: i18n("lazy"), value: "lazy" },
    ]

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        SettingsBanner {
            store: page.store
        }

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            type: Kirigami.MessageType.Warning
            visible: !!page.store.info.trial
            text: page.store.info.trial
                  ? i18n("Trying %1 (was %2). It isn't saved; stop the trial to go back.",
                         page.schedLabel(page.store.info.trial.trying), page.schedLabel(page.store.info.trial.was))
                  : ""
            actions: Kirigami.Action {
                text: i18n("Stop trying")
                icon.name: "media-playback-stop"
                onTriggered: page.store.call("EndSchedulerTrial", [], () => page.store.load())
            }
        }

        Kirigami.FormLayout {
            Layout.fillWidth: true

            Kirigami.Separator {
                Kirigami.FormData.isSection: true
                Kirigami.FormData.label: i18n("Scheduler policy")
            }
            QQC2.Label {
                Kirigami.FormData.label: i18n("Running now:")
                textFormat: Text.PlainText
                text: page.store.info.current_scheduler === "eevdf" || !page.store.info.current_scheduler
                      ? page.schedLabel("eevdf")
                      : i18n("scx_uQ, %1", page.modeLabel(page.store.info.current_mode || "auto"))
            }
            QQC2.Label {
                visible: page.uq.supported === false || page.uq.installed === false
                Layout.maximumWidth: Kirigami.Units.gridUnit * 24
                wrapMode: Text.WordWrap
                color: Kirigami.Theme.neutralTextColor
                textFormat: Text.PlainText
                text: page.uq.supported === false
                      ? i18n("This kernel can't run sched_ext schedulers (Arch's linux, linux-zen and linux-cachyos can).")
                      : i18n("scx_uQ isn't installed: install the scx-uq package.")
            }
            QQC2.Switch {
                Kirigami.FormData.label: i18n("sched_ext:")
                text: i18n("Run scdr's own scheduler (scx_uQ)")
                checked: (page.store.revision, page.store.effective(["sched_ext", "enable"]) === true)
                onToggled: page.store.set(["sched_ext", "enable"], checked)
            }
            ChoiceCombo {
                Kirigami.FormData.label: i18n("Mode:")
                enabled: (page.store.revision, page.store.effective(["sched_ext", "enable"]) === true)
                choices: (page.store.revision, page.withCurrent(page.schedChoices(page.store.baseValue(["sched_ext", "default"])),
                                                                page.store.layerValue(["sched_ext", "default"])))
                current: (page.store.revision, page.store.layerValue(["sched_ext", "default"]))
                onPicked: v => page.store.set(["sched_ext", "default"], v === null ? undefined : v)
            }
            ChoiceCombo {
                Kirigami.FormData.label: i18n("While a game runs:")
                enabled: (page.store.revision, page.store.effective(["sched_ext", "enable"]) === true)
                choices: (page.store.revision, page.withCurrent(page.schedChoices(page.store.baseValue(["sched_ext", "gaming"])),
                                                                page.store.layerValue(["sched_ext", "gaming"])))
                current: (page.store.revision, page.store.layerValue(["sched_ext", "gaming"]))
                onPicked: v => page.store.set(["sched_ext", "gaming"], v === null ? undefined : v)
            }
            Repeater {
                model: page.profiles
                delegate: ChoiceCombo {
                    required property string modelData
                    Kirigami.FormData.label: i18n("On %1:", modelData)
                    enabled: (page.store.revision, page.store.effective(["sched_ext", "enable"]) === true)
                    choices: (page.store.revision, page.withCurrent(page.schedChoices(page.store.baseValue(["sched_ext", "power", modelData])),
                                                                    page.store.layerValue(["sched_ext", "power", modelData])))
                    current: (page.store.revision, page.store.layerValue(["sched_ext", "power", modelData]))
                    onPicked: v => page.store.set(["sched_ext", "power", modelData], v === null ? undefined : v)
                }
            }
            QQC2.Label {
                Layout.maximumWidth: Kirigami.Units.gridUnit * 24
                wrapMode: Text.WordWrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: i18n("Automatic uses Gaming while a game runs, Power saving on the power-saver profile, Throughput once the screen has been locked for 30 seconds, and Desktop otherwise. A pinned choice wins, in this order: while a game runs, the power profile, the mode. If scx_uQ is stopped by hand, scdr leaves it stopped until its choice changes.")
            }

            Kirigami.Separator {
                Kirigami.FormData.isSection: true
                Kirigami.FormData.label: i18n("EEVDF (while scx_uQ doesn't run)")
            }
            ChoiceCombo {
                Kirigami.FormData.label: i18n("Preemption:")
                choices: page.preemptChoices
                current: (page.store.revision, page.store.layerValue(["eevdf", "preempt"]))
                onPicked: v => page.store.set(["eevdf", "preempt"], v === null ? undefined : v)
            }
            OptionalSpin {
                Kirigami.FormData.label: i18n("Base slice:")
                from: 100; to: 100000; suffix: " µs"
                value: (page.store.revision, page.store.layerValue(["eevdf", "base_slice_us"]))
                fallback: (page.store.revision, page.store.baseValue(["eevdf", "base_slice_us"]))
                onEdited: v => page.store.set(["eevdf", "base_slice_us"], v)
            }
            Repeater {
                model: page.profiles
                delegate: RowLayout {
                    id: eevdfRow
                    required property string modelData
                    Kirigami.FormData.label: i18n("On %1:", modelData)
                    ChoiceCombo {
                        choices: page.preemptChoices
                        current: (page.store.revision, page.store.layerValue(["eevdf", "power", eevdfRow.modelData, "preempt"]))
                        onPicked: v => page.store.set(["eevdf", "power", eevdfRow.modelData, "preempt"], v === null ? undefined : v)
                    }
                    OptionalSpin {
                        from: 100; to: 100000; suffix: " µs"
                        value: (page.store.revision, page.store.layerValue(["eevdf", "power", eevdfRow.modelData, "base_slice_us"]))
                        fallback: (page.store.revision, page.store.baseValue(["eevdf", "power", eevdfRow.modelData, "base_slice_us"]))
                        onEdited: v => page.store.set(["eevdf", "power", eevdfRow.modelData, "base_slice_us"], v)
                    }
                }
            }

        }

        Kirigami.Heading {
            level: 4
            text: i18n("Modes")
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            opacity: 0.8
            textFormat: Text.PlainText
            text: page.uq.description || ""
        }
        Repeater {
            model: page.uq.modes || []
            delegate: Kirigami.AbstractCard {
                id: card
                required property var modelData
                Layout.fillWidth: true
                contentItem: RowLayout {
                    spacing: Kirigami.Units.largeSpacing
                    ColumnLayout {
                        Layout.fillWidth: true
                        Kirigami.Heading {
                            level: 5
                            textFormat: Text.PlainText
                            text: card.modelData.label
                        }
                        QQC2.Label {
                            Layout.fillWidth: true
                            wrapMode: Text.WordWrap
                            opacity: 0.8
                            textFormat: Text.PlainText
                            text: card.modelData.description
                        }
                    }
                    QQC2.Button {
                        text: i18n("Try")
                        icon.name: "media-playback-start"
                        enabled: page.uq.installed === true && page.uq.supported === true
                        onClicked: page.store.call("TryScheduler", [page.modeValue(card.modelData.name)], () => page.store.load())
                        QQC2.ToolTip.text: i18n("Run it now without saving; stop the trial to go back")
                        QQC2.ToolTip.visible: hovered
                    }
                }
            }
        }
        QQC2.Button {
            text: i18n("Try the kernel's own scheduler")
            icon.name: "media-playback-start"
            onClicked: page.store.call("TryScheduler", ["eevdf"], () => page.store.load())
        }
    }
}
