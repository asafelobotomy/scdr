// Scheduler: scdr's own scheduler (scx_devbox) and its mode, the modes with trials, and the kernel's own knobs.
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.uq.settings

SettingsTab {
    id: tab

    required property var host

    title: "Scheduler"
    available: tab.host.ready && tab.host.settings !== null
    iconName: "preferences-system-performance"

    SettingsCard {
        title: "CPU scheduler"
        iconName: "cpu"
        help: "scdr runs its own scheduler, scx_devbox, and switches its mode on the fly."
        visible: tab.host.ready && tab.host.settings !== null
        Layout.fillWidth: true

        SchedulerSection {
            id: schedulerSection
            host: tab.host
        }
    }
    SettingsCard {
        title: "Modes"
        iconName: "view-list-details"
        help: "What each mode is for. Automatic picks one for you."
        visible: tab.host.ready && tab.host.settings !== null
        Layout.fillWidth: true

        ModesSection {
            id: modesSection
            host: tab.host
        }
    }
    SettingsCard {
        title: "Kernel scheduler"
        iconName: "applications-system"
        help: "Used while scx_devbox doesn't run."
        visible: tab.host.ready && tab.host.settings !== null
        Layout.fillWidth: true

        KernelSection {
            id: kernelSection
            host: tab.host
        }
    }
}
