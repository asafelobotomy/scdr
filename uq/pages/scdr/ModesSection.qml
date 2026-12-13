// scx_devbox's modes, each with what it is for and a trial run (TryScheduler, not saved; Stop
// trying goes back), plus a trial of the kernel's own scheduler for comparison.
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.uq.settings
import "schedulers.js" as Schedulers

ColumnLayout {
    id: section

    required property var host
    readonly property var s: host.settings
    readonly property bool canRun: s !== null && s.devbox.installed && s.devbox.supported

    visible: host.ready && s !== null
    Layout.fillWidth: true
    spacing: 6

    function tryMode(mode) {
        const arg = Schedulers.tryArg(mode);
        if (arg !== "")
            section.host.write("try", "TryScheduler", [arg]);
    }

    SettingRow {
        settingId: "scheduler-modes"
        label: "Scheduler modes"
        iconName: "view-list-details"
        highlight: section.host.highlight
        Layout.fillWidth: true
    }
    UqLabel {
        text: section.s ? section.s.devbox.description : ""
        color: section.host.mutedColor
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
    Repeater {
        model: section.s ? section.s.modes : []
        delegate: RowLayout {
            id: row
            required property var modelData
            Layout.fillWidth: true
            Layout.topMargin: 4
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                UqLabel {
                    text: row.modelData.label
                    font.bold: true
                }
                UqLabel {
                    text: row.modelData.description
                    color: section.host.mutedColor
                    wrapMode: Text.Wrap
                    Layout.fillWidth: true
                }
            }
            QQC2.Button {
                objectName: "try-" + row.modelData.name
                text: "Try"
                enabled: section.canRun && section.host.busy === ""
                onClicked: section.tryMode(row.modelData.name)
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 4
        UqLabel {
            text: "Kernel default: the kernel's own scheduler, for comparison."
            color: section.host.mutedColor
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        QQC2.Button {
            objectName: "try-eevdf"
            text: "Try"
            enabled: section.host.busy === ""
            onClicked: section.tryMode("eevdf")
        }
    }
    UqLabel {
        text: "Try runs a mode now without saving it; stop the trial to go back. Switching modes is instant; switching to or from the kernel's own scheduler takes a second or two."
        color: section.host.mutedColor
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
    AreaStatus {
        host: section.host
        areas: ["try"]
    }
}
