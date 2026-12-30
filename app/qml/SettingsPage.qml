pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami
import io.github.stainless5166.kommissar

/** The global settings. So far only who reads the text in pictures. */
Kirigami.ScrollablePage {
    id: page

    required property Settings settings

    readonly property string processor: processorBox.currentValue ?? "off"
    readonly property string auth: authBox.currentValue ?? "none"

    title: i18nc("@title:window", "Settings")

    Component.onCompleted: show()

    Connections {
        target: page.settings

        function onChanged(): void {
            page.show();
        }
    }

    function show(): void {
        const ocr = page.settings.ocr;
        if (ocr.processor === undefined) {
            return;
        }
        processorBox.currentIndex = processorBox.indexOfValue(ocr.processor);
        programField.text = ocr.tesseract.program;
        languagesField.text = ocr.tesseract.languages.join(", ");
        uriField.text = ocr.remote.uri;
        protocolBox.currentIndex = protocolBox.indexOfValue(ocr.remote.protocol);
        const auth = ocr.remote.auth;
        authBox.currentIndex = authBox.indexOfValue(auth.kind);
        userField.text = auth.user ?? "";
        headerField.text = auth.header ?? "";
        secretField.text = auth.secret ?? "";
    }

    function save(): void {
        const auth = {
            kind: page.auth
        };
        if (page.auth !== "none") {
            auth.secret = secretField.text.trim();
        }
        if (page.auth === "basic") {
            auth.user = userField.text.trim();
        }
        if (page.auth === "header") {
            auth.header = headerField.text.trim();
        }
        page.settings.saveOcr({
            processor: page.processor,
            tesseract: {
                program: programField.text.trim(),
                languages: languagesField.text.split(",").map(l => l.trim()).filter(l => l !== "")
            },
            remote: {
                uri: uriField.text.trim(),
                protocol: protocolBox.currentValue,
                auth: auth
            }
        });
    }

    actions: Kirigami.Action {
        icon.name: "dialog-ok-apply"
        text: i18nc("@action:button", "Apply")
        onTriggered: page.save()
    }

    header: Kirigami.InlineMessage {
        objectName: "settingsMessage"
        position: Kirigami.InlineMessage.Position.Header
        visible: true
        type: page.settings.errorText === "" ? Kirigami.MessageType.Information : Kirigami.MessageType.Error
        text: page.settings.errorText === "" ? page.settings.ocrStatus : page.settings.errorText
    }

    Kirigami.FormLayout {
        Kirigami.Separator {
            Kirigami.FormData.isSection: true
            Kirigami.FormData.label: i18nc("@title:group", "Text in pictures")
        }

        Controls.ComboBox {
            id: processorBox

            objectName: "processorBox"
            Kirigami.FormData.label: i18nc("@label:listbox", "OCR processor:")
            textRole: "text"
            valueRole: "value"
            model: [
                {
                    value: "off",
                    text: i18nc("@item:inlistbox OCR processor", "Off")
                },
                {
                    value: "internal",
                    text: i18nc("@item:inlistbox OCR processor", "Built in")
                },
                {
                    value: "tesseract",
                    text: i18nc("@item:inlistbox OCR processor", "Tesseract on this computer")
                },
                {
                    value: "remote",
                    text: i18nc("@item:inlistbox OCR processor", "Remote service")
                }
            ]
        }

        Controls.TextField {
            id: programField

            Kirigami.FormData.label: i18nc("@label:textbox", "Program:")
            visible: page.processor === "tesseract"
        }

        Controls.TextField {
            id: languagesField

            Kirigami.FormData.label: i18nc("@label:textbox", "Languages:")
            visible: page.processor === "tesseract"
            placeholderText: "eng, deu"
        }

        Controls.Label {
            visible: page.processor === "remote"
            width: Kirigami.Units.gridUnit * 20
            wrapMode: Text.Wrap
            text: i18nc("@info", "Pictures of your pages will be sent to this service.")
        }

        Controls.TextField {
            id: uriField

            Kirigami.FormData.label: i18nc("@label:textbox", "Address:")
            visible: page.processor === "remote"
            placeholderText: "https://"
            inputMethodHints: Qt.ImhUrlCharactersOnly
        }

        Controls.ComboBox {
            id: protocolBox

            Kirigami.FormData.label: i18nc("@label:listbox", "Protocol:")
            visible: page.processor === "remote"
            textRole: "text"
            valueRole: "value"
            model: [
                {
                    value: "json",
                    text: i18nc("@item:inlistbox protocol", "JSON")
                },
                {
                    value: "multipart",
                    text: i18nc("@item:inlistbox protocol", "Form upload")
                }
            ]
        }

        Controls.ComboBox {
            id: authBox

            Kirigami.FormData.label: i18nc("@label:listbox", "Sign in:")
            visible: page.processor === "remote"
            textRole: "text"
            valueRole: "value"
            model: [
                {
                    value: "none",
                    text: i18nc("@item:inlistbox sign in", "Not needed")
                },
                {
                    value: "bearer",
                    text: i18nc("@item:inlistbox sign in", "Token")
                },
                {
                    value: "basic",
                    text: i18nc("@item:inlistbox sign in", "Name and password")
                },
                {
                    value: "header",
                    text: i18nc("@item:inlistbox sign in", "Key in a header")
                }
            ]
        }

        Controls.TextField {
            id: userField

            Kirigami.FormData.label: i18nc("@label:textbox", "User name:")
            visible: page.processor === "remote" && page.auth === "basic"
        }

        Controls.TextField {
            id: headerField

            Kirigami.FormData.label: i18nc("@label:textbox", "Header:")
            visible: page.processor === "remote" && page.auth === "header"
            placeholderText: "X-Api-Key"
        }

        Controls.TextField {
            id: secretField

            Kirigami.FormData.label: i18nc("@label:textbox", "Password store entry:")
            visible: page.processor === "remote" && page.auth !== "none"
            placeholderText: i18nc("@info:placeholder", "Its name, not the password")
        }
    }
}
