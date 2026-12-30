pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Dialogs
import org.kde.kirigami as Kirigami
import io.github.stainless5166.kommissar

Kirigami.ApplicationWindow {
    id: root

    title: root.document.name === "" ? i18nc("@title:window", "Kommissar") : i18nc("@title:window %1 file name", "%1 — Kommissar", root.document.name)
    width: Kirigami.Units.gridUnit * 64
    height: Kirigami.Units.gridUnit * 42
    minimumWidth: Kirigami.Units.gridUnit * 36
    minimumHeight: Kirigami.Units.gridUnit * 20

    /** Shows as soon as possible whether the engine can be used at all. */
    property WorkerClient worker: WorkerClient {}
    property Document document: Document {}
    property Settings settings: Settings {}
    /** The original, or its clean copy once there is one. */
    readonly property Document shown: root.document.result ?? root.document

    Component.onCompleted: {
        worker.start();
        settings.load();
    }

    function openSettings(): void {
        root.pageStack.pushDialogLayer(settingsPage, {}, {
            title: i18nc("@title:window", "Settings"),
            width: Kirigami.Units.gridUnit * 32,
            height: Kirigami.Units.gridUnit * 26
        });
    }

    Component {
        id: settingsPage

        SettingsPage {
            settings: root.settings
        }
    }

    Connections {
        target: root.document

        function onNotice(text: string): void {
            root.showPassiveNotification(text);
        }
    }

    Connections {
        target: root.document.result

        function onNotice(text: string): void {
            root.showPassiveNotification(text, "long");
        }
        function onSaved(): void {
            root.showPassiveNotification(i18nc("@info:status", "The clean copy was saved."));
        }
    }

    FileDialog {
        id: openDialog

        title: i18nc("@title:window", "Open Document")
        nameFilters: [i18nc("@item:inlistbox file type", "PDF documents (*.pdf)")]
        onAccepted: root.document.open(selectedFile)
    }

    FileDialog {
        id: saveDialog

        title: i18nc("@title:window", "Save Clean Copy")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "pdf"
        nameFilters: openDialog.nameFilters
        onAccepted: root.shown.save(selectedFile)
    }

    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onDropped: drop => {
            if (drop.urls.length > 0) {
                root.document.open(drop.urls[0]);
            }
        }
    }

    pageStack.initialPage: Kirigami.Page {
        id: page

        readonly property bool isResult: root.shown !== root.document
        readonly property bool isOpen: root.document.state === Document.Ready

        title: isResult ? i18nc("@title", "Clean Copy") : isOpen ? i18nc("@title", "Original") : i18nc("@title", "Kommissar")
        padding: 0

        actions: [
            Kirigami.Action {
                icon.name: "document-open"
                text: i18nc("@action:button", "Open…")
                shortcut: StandardKey.Open
                visible: !page.isResult
                onTriggered: openDialog.open()
            },
            Kirigami.Action {
                id: markAction

                icon.name: "draw-rectangle"
                text: i18nc("@action:button draw rectangles over what has to go", "Mark Area")
                shortcut: "Ctrl+M"
                checkable: true
                visible: page.isOpen && !page.isResult
            },
            Kirigami.Action {
                id: hiddenAction

                icon.name: "view-visible"
                text: i18nc("@action:button", "Show Hidden Text")
                shortcut: "Ctrl+H"
                checkable: true
                visible: page.isOpen
            },
            Kirigami.Action {
                icon.name: "edit-clear-all"
                text: i18nc("@action:button", "Create Clean Copy")
                shortcut: "Ctrl+Return"
                visible: page.isOpen && !page.isResult
                enabled: !root.document.scanning && !root.document.cleaning
                onTriggered: root.document.clean()
            },
            Kirigami.Action {
                icon.name: "go-previous"
                text: i18nc("@action:button", "Back to Original")
                shortcut: StandardKey.Back
                visible: page.isResult
                onTriggered: root.document.discardResult()
            },
            Kirigami.Action {
                icon.name: "document-save-as"
                text: i18nc("@action:button", "Save As…")
                shortcut: StandardKey.Save
                visible: page.isResult
                enabled: root.shown.check === Document.Passed
                onTriggered: saveDialog.open()
            },
            Kirigami.Action {
                icon.name: "configure"
                text: i18nc("@action:button", "Settings…")
                shortcut: StandardKey.Preferences
                displayHint: Kirigami.DisplayHint.AlwaysHide
                onTriggered: root.openSettings()
            }
        ]

        DocumentView {
            objectName: "documentView"
            anchors.fill: parent
            visible: page.isOpen
            document: root.shown
            isResult: page.isResult
            marking: markAction.checked && !page.isResult
            showHidden: hiddenAction.checked
        }

        Kirigami.LoadingPlaceholder {
            anchors.centerIn: parent
            visible: root.document.state === Document.Loading || (root.document.state === Document.Empty && root.worker.state === WorkerClient.Starting)
            text: root.document.state === Document.Loading ? i18nc("@info:status", "Opening the document…") : i18nc("@info:status", "Starting the engine…")
            helpfulAction: Kirigami.Action {
                icon.name: "dialog-cancel"
                text: i18nc("@action:button", "Cancel")
                enabled: root.document.state === Document.Loading
                visible: enabled
                onTriggered: root.document.cancel()
            }
        }

        Kirigami.PlaceholderMessage {
            objectName: "readyMessage"
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: root.document.state === Document.Empty && root.worker.state === WorkerClient.Ready
            icon.name: "application-pdf"
            text: i18nc("@info:status", "Open or drop a PDF document")
            explanation: i18nc("@info", "Kommissar shows everything in it, including what you normally cannot see, and makes a copy without what you want to remove. Nothing leaves this computer.")
            helpfulAction: Kirigami.Action {
                icon.name: "document-open"
                text: i18nc("@action:button", "Open…")
                onTriggered: openDialog.open()
            }
        }

        Kirigami.PlaceholderMessage {
            objectName: "failedMessage"
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: root.document.state === Document.Empty && root.worker.state === WorkerClient.Failed
            type: Kirigami.PlaceholderMessage.Type.Actionable
            icon.name: "dialog-error"
            text: i18nc("@info:status", "The engine is not available")
            explanation: root.worker.errorText
            helpfulAction: Kirigami.Action {
                icon.name: "view-refresh"
                text: i18nc("@action:button", "Try Again")
                onTriggered: root.worker.start()
            }
        }

        Kirigami.PlaceholderMessage {
            objectName: "documentFailedMessage"
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: root.document.state === Document.Failed
            icon.name: "dialog-error"
            text: i18nc("@info:status %1 file name", "%1 cannot be opened", root.document.name)
            explanation: root.document.errorText
        }
    }
}
