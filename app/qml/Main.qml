pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigami as Kirigami
import io.github.stainless5166.kommissar

Kirigami.ApplicationWindow {
    id: root

    title: i18nc("@title:window", "Kommissar")
    width: Kirigami.Units.gridUnit * 40
    height: Kirigami.Units.gridUnit * 28
    minimumWidth: Kirigami.Units.gridUnit * 20
    minimumHeight: Kirigami.Units.gridUnit * 16

    property WorkerClient worker: WorkerClient {}

    Component.onCompleted: worker.start()

    pageStack.initialPage: Kirigami.Page {
        title: i18nc("@title", "Engine status")

        Kirigami.LoadingPlaceholder {
            anchors.centerIn: parent
            visible: root.worker.state === WorkerClient.Starting
            text: i18nc("@info:status", "Starting the engine…")
        }

        Kirigami.PlaceholderMessage {
            objectName: "readyMessage"
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: root.worker.state === WorkerClient.Ready
            icon.name: "security-high"
            text: i18nc("@info:status", "Engine ready")
            explanation: i18nc("@info %1 version number, %2 list of technologies", "Version %1, sandboxed with %2. Opening documents is not available yet.", root.worker.version, root.worker.sandbox.join(", "))
        }

        Kirigami.PlaceholderMessage {
            objectName: "failedMessage"
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: root.worker.state === WorkerClient.Failed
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
    }
}
