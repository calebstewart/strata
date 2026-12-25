// The widgets on one empty desktop (#403), in two columns at the screen's
// edges, leaving its middle to the wallpaper. The names come from
// programs.strata.desktop.widgets, in order; one with nothing to show (no
// location for weather, no calendars, Projects on a project's workspace,
// issues on Home or for a project without GitHub, no player) drops out, and
// the next moves up. desktop.js splits them into the left and right
// columns so the taller is as short as it can be, and drops widgets from
// the end of the list when they do not fit.
//
// It exists only while the desktop shows (DesktopWindow's Loader), so its
// timer, the issues card's GitHub reads and the system card's sampling
// stop whenever it is covered.
import QtQuick
import ".."
import "../agents"
import "desktop.js" as Desktop

Item {
    id: root

    property var names: []
    // MediaInfo (the overlay's), or null.
    property var media: null
    // The project on this workspace, or null for Home.
    property var project: null
    // The system card's samples (SysmonWatch), or null.
    property var sysmon: null

    readonly property var calendar: StrataState.connected ? (StrataState.parts.calendar ?? null) : null
    // Null without programs.strata.location.
    readonly property var weather: StrataState.connected ? (StrataState.parts.weather ?? null) : null
    readonly property var shownNames: Desktop.shown(names, {
        weather: !!weather,
        agenda: !!calendar && calendar.configured === true,
        issues: githubFeed.item?.showable === true,
        projects: project === null,
        media: (media?.players?.length ?? 0) > 0
    })
    readonly property real columnWidth: Math.min(Theme.desktopColumnWidth, width / 3)
    readonly property real gap: Theme.spaceL
    // A list widget is never taller than half the screen.
    readonly property real maxListHeight: Math.floor(height / 2)

    // Index into shownNames -> {x, y}; absent: dropped for room.
    property var places: ({})
    // The weather card is on screen: listed, with a location, and placed.
    // Only then is the weather fetched (DesktopShown).
    readonly property bool weatherShown: {
        const i = shownNames.indexOf("weather");
        return i >= 0 && places[i] !== undefined;
    }

    // The clock ticks as the minute turns.
    property date now: new Date()

    Timer {
        id: tick

        running: true
        interval: Desktop.untilNextMinute(Date.now())
        onTriggered: {
            root.now = new Date();
            interval = Desktop.untilNextMinute(Date.now());
            restart();
        }
    }

    function relayout() {
        const heights = [];
        for (let i = 0; i < repeater.count; i++)
            heights.push(repeater.itemAt(i)?.item?.implicitHeight ?? 0);
        const [left, right] = Desktop.columns(heights, height, gap);
        const out = {};
        let y = 0;
        for (const i of left) {
            out[i] = { x: 0, y: y };
            y += heights[i] + gap;
        }
        y = 0;
        for (const i of right) {
            out[i] = { x: width - columnWidth, y: y };
            y += heights[i] + gap;
        }
        places = out;
    }

    onShownNamesChanged: Qt.callLater(relayout)
    onWidthChanged: Qt.callLater(relayout)
    onHeightChanged: Qt.callLater(relayout)

    Component {
        id: clockCard

        ClockCard {
            now: root.now
        }
    }

    Component {
        id: weatherCard

        WeatherCard {
            part: root.weather
            now: root.now
        }
    }

    Component {
        id: agendaCard

        AgendaCard {
            part: root.calendar
            now: root.now
        }
    }

    Component {
        id: agentsCard

        AgentsCard {
            projectId: root.project?.id ?? null
            projectName: root.project?.name ?? ""
            maxHeight: root.maxListHeight
        }
    }

    // The issues card's reads, on a project's workspace when the list has
    // it: made before the card, so the card comes only once GitHub has
    // answered (and not for a project without GitHub).
    Loader {
        id: githubFeed

        active: root.project !== null && (root.names ?? []).includes("issues")
        sourceComponent: GithubFeed {
            projectId: root.project?.id ?? null
            placed: root.places[root.shownNames.indexOf("issues")] !== undefined
        }
    }

    Component {
        id: issuesCard

        IssuesCard {
            feed: githubFeed.item
            maxHeight: root.maxListHeight
        }
    }

    Component {
        id: projectsCard

        ProjectsCard {
            maxHeight: root.maxListHeight
        }
    }

    Component {
        id: systemCard

        SystemCard {
            source: root.sysmon
        }
    }

    Component {
        id: mediaCard

        MediaWidget {
            media: root.media
        }
    }

    // The cards stay when the list is worked out again (every calendar or
    // player change makes a new array), so a card is made only when its
    // widget comes, and the system card's watch is not restarted.
    KeyedModel {
        id: keyed

        keys: root.shownNames
    }

    Repeater {
        id: repeater

        model: keyed

        Loader {
            id: slot

            // The widget's name.
            required property string key
            required property int index

            readonly property var place: root.places[index] ?? null

            visible: place !== null
            x: place?.x ?? 0
            y: place?.y ?? 0
            width: root.columnWidth
            height: item?.implicitHeight ?? 0
            sourceComponent: ({
                    clock: clockCard,
                    weather: weatherCard,
                    agenda: agendaCard,
                    agents: agentsCard,
                    issues: issuesCard,
                    projects: projectsCard,
                    system: systemCard,
                    media: mediaCard
                })[key] ?? null

            // A card grows or shrinks with its content (an agent starting,
            // a player going): the columns are split again.
            onHeightChanged: Qt.callLater(root.relayout)
            onLoaded: Qt.callLater(root.relayout)
        }
    }
}
