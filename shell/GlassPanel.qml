// A glass surface: the translucent panel colour, a hairline border and a drop
// shadow, from the Theme glass tokens. Hyprland blurs what is behind it (the
// layer rules in nix/hm/hyprland.nix), so the layer surface that holds a
// GlassPanel must be one of those namespaces, and must leave room around the
// panel for the shadow: `shadowRoom`.
//
// Content goes inside like any Rectangle. Override `color`, `border.color` or
// `radius` for a variant.
import QtQuick
import QtQuick.Effects

Rectangle {
    id: panel

    // How far the shadow reaches past the panel's edge.
    readonly property real shadowRoom: Theme.shadowRadius + Theme.shadowOffsetY

    radius: Theme.radiusPanel
    color: Theme.glass
    border.width: Theme.hairline
    border.color: Theme.glassBorder

    RectangularShadow {
        anchors.fill: parent
        z: -1
        radius: panel.radius
        blur: Theme.shadowRadius
        offset.y: Theme.shadowOffsetY
        color: Theme.shadow
    }
}
