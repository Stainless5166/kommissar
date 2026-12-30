#pragma once

#include <QObject>
#include <QProcess>
#include <QVariantMap>
#include <qqmlregistration.h>

/**
 * The global settings, which are shared with the command line.
 *
 * They are read, checked and written by the `kommissar config` command, so that
 * there is one understanding of the file.
 */
class Settings : public QObject {
    Q_OBJECT
    QML_ELEMENT

    /** Everything about text recognition, as in the settings file. */
    Q_PROPERTY(QVariantMap ocr READ ocr NOTIFY changed)
    /** Whether the chosen processor can be used, in words. */
    Q_PROPERTY(QString ocrStatus READ ocrStatus NOTIFY changed)
    Q_PROPERTY(QString errorText READ errorText NOTIFY changed)

public:
    explicit Settings(QObject *parent = nullptr);
    ~Settings() override;
    Q_DISABLE_COPY_MOVE(Settings)

    Q_INVOKABLE void load();
    Q_INVOKABLE void saveOcr(const QVariantMap &ocr);

    [[nodiscard]] QVariantMap ocr() const;
    [[nodiscard]] QString ocrStatus() const;
    [[nodiscard]] QString errorText() const;

Q_SIGNALS:
    void changed();

private:
    void run(const QString &option, const QByteArray &input);
    void finish(bool succeeded);

    QProcess m_process;
    QVariantMap m_config;
    QString m_status;
    QString m_errorText;
};
