pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import io.github.stainless5166.kommissar

/** The pages of a document, next to a list of everything found in it. */
RowLayout {
    id: view

    required property Document document
    required property bool isResult
    required property bool marking
    required property bool showHidden

    property int selected: -1
    property real zoom: 1

    spacing: 0

    onDocumentChanged: selected = -1
    onMarkingChanged: document.clearSelection()

    /** Points an item out and scrolls to it. */
    function select(item: int): void {
        view.selected = item;
        const entry = view.document.items[item];
        if (entry.page > 0) {
            pages.positionViewAtIndex(entry.page - 1, ListView.Beginning);
            const size = view.document.pages[entry.page - 1];
            const target = pages.contentY + entry.top * pages.pageWidth / size.width - pages.height / 3;
            pages.contentY = Math.max(pages.originY, Math.min(target, pages.originY + pages.contentHeight - pages.height));
        }
    }

    /** Changes the list without scrolling it back to the start. */
    function keepPosition(change: var): void {
        const position = items.contentY;
        change();
        items.forceLayout();
        items.contentY = Math.max(items.originY, Math.min(position, items.originY + items.contentHeight - items.height));
    }

    Controls.ScrollView {
        Layout.fillWidth: true
        Layout.fillHeight: true

        background: Rectangle {
            Kirigami.Theme.colorSet: Kirigami.Theme.View
            Kirigami.Theme.inherit: false
            color: Kirigami.Theme.alternateBackgroundColor
        }

        ListView {
            id: pages

            readonly property real pageWidth: Math.max(100, (width - Kirigami.Units.gridUnit * 3) * view.zoom)

            objectName: "pages"
            model: view.document.pages
            spacing: Kirigami.Units.gridUnit
            topMargin: spacing
            bottomMargin: spacing
            contentWidth: Math.max(width, pageWidth + Kirigami.Units.gridUnit * 3)
            flickableDirection: Flickable.AutoFlickIfNeeded
            interactive: !view.marking
            // Pages next to the visible ones, so that scrolling does not wait.
            cacheBuffer: height

            delegate: Item {
                id: sheet

                required property var modelData
                required property int index
                readonly property real pointSize: pages.pageWidth / modelData.width

                width: pages.contentWidth
                height: modelData.height * pointSize

                PageItem {
                    id: pageItem

                    anchors.centerIn: parent
                    width: pages.pageWidth
                    height: parent.height
                    document: view.document
                    page: sheet.index + 1
                    showHidden: view.showHidden
                    selected: view.selected

                    Accessible.role: Accessible.Graphic
                    Accessible.name: i18nc("@info:whatsthis", "Page %1", page)

                    Controls.Label {
                        anchors.centerIn: parent
                        visible: pageItem.status === PageItem.Failed
                        color: "black"
                        text: i18nc("@info:status", "This page cannot be shown")
                    }

                    MouseArea {
                        id: mouse

                        property point start
                        readonly property rect box: Qt.rect(Math.min(start.x, mouseX), Math.min(start.y, mouseY), Math.abs(mouseX - start.x), Math.abs(mouseY - start.y))

                        anchors.fill: parent
                        objectName: "pageMouse"
                        cursorShape: view.marking ? Qt.CrossCursor : Qt.IBeamCursor
                        // Dragging marks or selects. The wheel and the bars scroll.
                        preventStealing: true

                        /** Whether the mouse moved far enough to mean more than a click. */
                        property bool dragged

                        onPressed: event => {
                            start = Qt.point(event.x, event.y);
                            dragged = false;
                            view.document.clearSelection();
                        }
                        onPositionChanged: event => {
                            dragged = dragged || Math.hypot(event.x - start.x, event.y - start.y) >= Application.styleHints.startDragDistance;
                            if (dragged && !view.marking) {
                                const s = sheet.pointSize;
                                view.document.select(pageItem.page, Qt.point(start.x / s, start.y / s), Qt.point(event.x / s, event.y / s));
                            }
                        }
                        onReleased: {
                            if (view.marking) {
                                const s = sheet.pointSize;
                                view.document.addBox(pageItem.page, Qt.rect(box.x / s, box.y / s, box.width / s, box.height / s));
                            }
                        }
                        onClicked: event => {
                            if (!view.marking && !dragged) {
                                const item = view.document.itemAt(pageItem.page, Qt.point(event.x / sheet.pointSize, event.y / sheet.pointSize));
                                view.selected = item;
                                if (item >= 0) {
                                    items.positionViewAtIndex(item, ListView.Contain);
                                }
                            }
                        }
                    }

                    Rectangle {
                        x: mouse.box.x
                        y: mouse.box.y
                        width: mouse.box.width
                        height: mouse.box.height
                        visible: view.marking && mouse.pressed
                        color: Qt.rgba(0.08, 0.08, 0.08, 0.5)
                    }
                }
            }
        }
    }

    Kirigami.Separator {
        Layout.fillHeight: true
    }

    ColumnLayout {
        Layout.preferredWidth: Kirigami.Units.gridUnit * 20
        Layout.maximumWidth: Kirigami.Units.gridUnit * 20
        Layout.fillHeight: true
        spacing: 0

        ColumnLayout {
            Layout.fillWidth: true
            Layout.margins: Kirigami.Units.smallSpacing
            spacing: Kirigami.Units.smallSpacing

            Kirigami.InlineMessage {
                objectName: "checkMessage"
                Layout.fillWidth: true
                visible: view.isResult
                type: view.document.check === Document.Passed ? Kirigami.MessageType.Positive : view.document.check === Document.Failed ? Kirigami.MessageType.Error : Kirigami.MessageType.Information
                text: {
                    switch (view.document.check) {
                    case Document.Passed:
                        return [i18nc("@info", "Everything you marked is gone. Please look through the copy before you save it.")].concat(view.document.report).join(" ");
                    case Document.Failed:
                        return i18nc("@info", "Something you marked is still in this copy, so it cannot be saved.");
                    default:
                        return i18nc("@info:status", "Checking the copy…");
                    }
                }
            }

            Kirigami.InlineMessage {
                objectName: "cleanErrorMessage"
                Layout.fillWidth: true
                visible: view.document.cleanError !== ""
                type: Kirigami.MessageType.Error
                text: view.document.canUsePictures ? i18nc("@info %1 reason", "%1 It can be turned into a picture instead. Its text can then no longer be selected.", view.document.cleanError) : view.document.cleanError
                actions: Kirigami.Action {
                    icon.name: "image-x-generic"
                    text: i18nc("@action:button", "Use Pictures Where Needed")
                    visible: view.document.canUsePictures
                    onTriggered: view.document.clean(true)
                }
            }

            Repeater {
                model: view.document.warnings

                Kirigami.InlineMessage {
                    required property string modelData

                    Layout.fillWidth: true
                    visible: true
                    type: Kirigami.MessageType.Warning
                    text: modelData
                }
            }

            Kirigami.ActionTextField {
                id: termField

                function submit(): void {
                    view.document.addTerm(text);
                    clear();
                }

                objectName: "termField"
                Layout.fillWidth: true
                visible: !view.isResult
                placeholderText: i18nc("@info:placeholder", "Remove a name or other text…")
                Accessible.name: i18nc("@label:textbox", "Text to remove everywhere")
                onAccepted: submit()
                rightActions: Kirigami.Action {
                    icon.name: "list-add"
                    text: i18nc("@action:button", "Remove This Text Everywhere")
                    visible: termField.text !== ""
                    onTriggered: termField.submit()
                }
            }

            Controls.CheckBox {
                Layout.fillWidth: true
                visible: view.document.hasUnseenText && !view.isResult
                text: i18nc("@option:check", "Remove text you cannot see")
                checked: view.document.removeUnseenText
                onToggled: view.document.removeUnseenText = checked
            }

            ColumnLayout {
                objectName: "selectionMessage"
                Layout.fillWidth: true
                visible: view.document.selectedText !== "" && !view.isResult
                spacing: Kirigami.Units.smallSpacing

                Controls.Label {
                    Layout.fillWidth: true
                    text: i18nc("@info %1 the selected text", "Selected: “%1”", view.document.selectedText.replace(/\s+/g, " "))
                    // Text from the document must not be read as markup.
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 3
                    wrapMode: Text.Wrap
                }
                RowLayout {
                    Controls.Button {
                        action: Kirigami.Action {
                            icon.name: "edit-delete-remove"
                            text: i18nc("@action:button remove the selected text", "Remove Here")
                            shortcut: "Delete"
                            enabled: view.document.selectedText !== "" && !view.isResult
                            onTriggered: view.document.removeSelection(false)
                        }
                    }
                    Controls.Button {
                        action: Kirigami.Action {
                            icon.name: "edit-select-all"
                            text: i18nc("@action:button remove the selected text", "Remove Everywhere")
                            shortcut: "Shift+Delete"
                            enabled: view.document.selectedText !== "" && !view.isResult
                            onTriggered: view.document.removeSelection(true)
                        }
                    }
                }
            }

            RowLayout {
                visible: view.document.scanning || view.document.cleaning

                Controls.BusyIndicator {
                    implicitHeight: Kirigami.Units.iconSizes.medium
                    implicitWidth: implicitHeight
                }
                Controls.Label {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    text: view.document.cleaning ? i18nc("@info:status", "Creating the clean copy…") : i18nc("@info:status", "Searching the document…")
                }
                Controls.ToolButton {
                    objectName: "cancelButton"
                    icon.name: "dialog-cancel"
                    text: i18nc("@action:button", "Cancel")
                    onClicked: view.document.cancel()
                }
            }
        }

        Controls.ScrollView {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ListView {
                id: items

                objectName: "items"
                model: view.document.items
                clip: true

                // The sections of a ListView do not work with a list from C++.
                delegate: ColumnLayout {
                    id: row

                    required property var modelData
                    required property int index

                    width: ListView.view.width
                    spacing: 0

                    Kirigami.ListSectionHeader {
                        objectName: "sectionHeader"
                        Layout.fillWidth: true
                        visible: row.index === 0 || view.document.items[row.index - 1]?.section !== row.modelData.section
                        text: row.modelData.section
                    }

                    Controls.ItemDelegate {
                        id: entry

                        readonly property var modelData: row.modelData
                        readonly property int index: row.index

                        Layout.fillWidth: true
                        highlighted: view.selected === index
                        text: modelData.title
                        onClicked: view.select(index)

                        leftPadding: Kirigami.Units.largeSpacing + entry.modelData.depth * Kirigami.Units.gridUnit

                        contentItem: RowLayout {
                            spacing: Kirigami.Units.smallSpacing

                            Controls.ToolButton {
                                visible: entry.modelData.expandable
                                icon.name: entry.modelData.expanded ? "arrow-down" : "arrow-right"
                                display: Controls.AbstractButton.IconOnly
                                text: entry.modelData.expanded ? i18nc("@action:button", "Collapse") : i18nc("@action:button", "Expand")
                                onClicked: view.keepPosition(() => view.document.setExpanded(entry.index, !entry.modelData.expanded))
                            }

                            Controls.CheckBox {
                                visible: entry.modelData.tickable && !view.isResult
                                checkState: view.document.ticks[entry.index] ?? Qt.Unchecked
                                // Partly ticked is only shown, never chosen.
                                nextCheckState: () => checkState === Qt.Checked ? Qt.Unchecked : Qt.Checked
                                Accessible.name: i18nc("@option:check %1 text from the document", "Remove %1", entry.modelData.title)
                                onClicked: {
                                    const ticked = checkState === Qt.Checked;
                                    view.document.setTicked(entry.index, ticked);
                                    checkState = Qt.binding(() => view.document.ticks[entry.index] ?? Qt.Unchecked);
                                }
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 0

                                Controls.Label {
                                    Layout.fillWidth: true
                                    text: entry.modelData.title
                                    // Text from the document must not be read as markup.
                                    textFormat: Text.PlainText
                                    elide: Text.ElideRight
                                    maximumLineCount: entry.highlighted ? 12 : 2
                                    wrapMode: Text.Wrap
                                }
                                Controls.Label {
                                    Layout.fillWidth: true
                                    text: entry.modelData.details
                                    textFormat: Text.PlainText
                                    elide: Text.ElideRight
                                    font: Kirigami.Theme.smallFont
                                    opacity: 0.75
                                }
                            }

                            Controls.ToolButton {
                                id: partButton

                                visible: entry.modelData.part >= 0 && !view.isResult
                                icon.name: "overflow-menu"
                                display: Controls.AbstractButton.IconOnly
                                text: i18nc("@action:button", "What Stays")
                                Controls.ToolTip.text: text
                                Controls.ToolTip.visible: hovered
                                onClicked: partMenu.popup(partButton, 0, partButton.height)

                                Controls.Menu {
                                    id: partMenu

                                    Controls.MenuItem {
                                        text: i18nc("@option:radio", "Remove All of It")
                                        checkable: true
                                        checked: entry.modelData.part === Document.Nothing
                                        onTriggered: view.keepPosition(() => view.document.setPart(entry.index, Document.Nothing))
                                    }
                                    Controls.MenuItem {
                                        text: i18nc("@option:radio", "Keep the Last Initial")
                                        checkable: true
                                        checked: entry.modelData.part === Document.LastInitial
                                        onTriggered: view.keepPosition(() => view.document.setPart(entry.index, Document.LastInitial))
                                    }
                                    Controls.MenuItem {
                                        text: i18nc("@option:radio", "Keep All Initials")
                                        checkable: true
                                        checked: entry.modelData.part === Document.Initials
                                        onTriggered: view.keepPosition(() => view.document.setPart(entry.index, Document.Initials))
                                    }
                                }
                            }

                            Controls.ToolButton {
                                visible: entry.modelData.removable
                                icon.name: "edit-delete-remove"
                                display: Controls.AbstractButton.IconOnly
                                text: i18nc("@action:button", "Do Not Remove This")
                                Controls.ToolTip.text: text
                                Controls.ToolTip.visible: hovered
                                onClicked: view.document.removeItem(entry.index)
                            }
                        }
                    }
                }

                Kirigami.PlaceholderMessage {
                    anchors.centerIn: parent
                    width: parent.width - Kirigami.Units.gridUnit * 2
                    visible: items.count === 0 && !view.document.scanning
                    text: i18nc("@info:status", "Nothing found")
                    explanation: i18nc("@info", "This does not mean that there is nothing. Please read the pages as well.")
                }
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }

        RowLayout {
            Layout.margins: Kirigami.Units.smallSpacing

            Controls.Label {
                text: i18nc("@label:slider", "Zoom")
            }
            Controls.Slider {
                Layout.fillWidth: true
                from: 0.4
                to: 3
                value: view.zoom
                Accessible.name: i18nc("@label:slider", "Zoom")
                onMoved: view.zoom = value
            }
        }
    }
}
