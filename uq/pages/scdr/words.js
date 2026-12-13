.pragma library
.import "logic.js" as Logic
// The Scheduling page's words: questions it asks, labels and one-line summaries. No Qt calls,
// so Node tests it.

// Questions the page asks itself before a D-Bus write (uQ asks for [[command]]s on its own).
var CONFIRMS = {
    "rule-remove": "Remove your rule for %s?",
    "profile-remove": "Delete the profile %s?",
    "profile-revert": "Undo your changes to the profile %s?"
};

function roleLabel(role) {
    switch (role) {
    case "foreground": return "The app you're using";
    case "audio": return "Apps playing sound";
    case "game": return "Games";
    case "background": return "Apps in the background when the CPU is busy";
    default: return Logic.clip(role, 60);
    }
}

function confirmText(id, arg) {
    var t = CONFIRMS[id] || "";
    return t.split("%s").join(arg === undefined ? "" : String(arg));
}

function pressureText(state) {
    return state && state.cpuPressure !== null ? "CPU busy: " + Math.round(state.cpuPressure) + " %" : "";
}

function managedText(state) {
    var n = state ? state.managed : 0;
    return n + (n === 1 ? " app managed" : " apps managed");
}

function boostedLine(b) {
    return b.name + " — " + b.profile;
}

function boostedCount(n) {
    return n + (n === 1 ? " app is boosted now" : " apps are boosted now");
}

// "desktop · the app you're using" for a boosted app: its profile, and the role or rule behind it.
function boostedDetail(b) {
    var why = b.role !== "" ? roleLabel(b.role).toLowerCase() : "your rule";
    return b.profile + " · " + why;
}

function trialText(trial) {
    if (!trial)
        return "";
    return "Trying " + trial.trying + " (was " + trial.was + "). It isn't saved; stop the trial to go back.";
}

// What runs now, in a line: "scx_devbox, Gaming", "Kernel default", or why scx_devbox can't run.
function runningText(settings) {
    if (!settings || settings.currentScheduler === "")
        return "";
    var now = settings.currentScheduler + (settings.currentMode !== "" ? ", " + settings.currentMode : "");
    var why = "";
    if (settings.currentScheduler === "Kernel default" && settings.schedExt) {
        if (!settings.devbox.supported)
            why = " This kernel can't run scx_devbox (linux-zen and linux-cachyos can).";
        else if (!settings.devbox.installed)
            why = " scx_devbox isn't installed: install the scx-devbox package.";
    }
    return "Running now: " + now + "." + why;
}

function cardText(card) {
    return card.description !== "" ? card.description : "No description.";
}
