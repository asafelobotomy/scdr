// The popup's scroll bar, like the shell's own: a thin handle that stays while there is more than
// fits, and drags. Its width and whether it hides follow uQ's Settings (Theme.scrollSize and
// scrollAutoHide, uQ 0.3.112+; thin and always there on an older one).
import QtQuick

Rectangle {
    id: bar

    required property Flickable flick
    /// ctx.Theme, or null before the shell has set it.
    property var theme: null
    readonly property bool needed: flick.contentHeight > flick.height + 1
    /// What the content leaves free for it.
    readonly property int room: needed ? width + 4 : 0
    readonly property bool hides: theme !== null && theme.scrollAutoHide === true

    visible: needed
    x: flick.x + flick.width - width
    y: flick.y + (flick.height - height) * Math.max(0, Math.min(1, flick.contentY / Math.max(1, flick.contentHeight - flick.height)))
    width: theme && theme.scrollSize > 0 ? theme.scrollSize : 4
    height: Math.max(24, flick.height * flick.height / Math.max(1, flick.contentHeight))
    radius: width / 2
    color: grab.pressed && theme ? theme.accent : theme ? theme.text : "grey"
    opacity: hides && !recent.running && !grab.containsMouse && !grab.pressed ? 0
             : grab.pressed ? 1 : grab.containsMouse ? 0.65 : 0.45

    Connections {
        target: bar.flick
        function onContentYChanged() { recent.restart(); }
    }
    Timer { id: recent; interval: 1000 }
    MouseArea {
        id: grab
        // Easier to hit than it is wide.
        anchors { fill: parent; leftMargin: -3; rightMargin: -3 }
        hoverEnabled: true
        preventStealing: true
        property real held: 0
        onPressed: mouse => held = mouse.y
        onPositionChanged: mouse => {
            if (!pressed)
                return;
            const top = grab.mapToItem(bar.flick, 0, mouse.y - held).y;
            const part = Math.max(0, Math.min(1, top / Math.max(1, bar.flick.height - bar.height)));
            bar.flick.contentY = part * (bar.flick.contentHeight - bar.flick.height);
        }
    }
}
