#pragma once

#include "framing.h"

#include <QJsonObject>
#include <QObject>
#include <QProcess>
#include <QStringList>
#include <QTimer>
#include <qqmlregistration.h>

/**
 * Starts the sandboxed engine and talks to it.
 *
 * This class never touches document content itself.
 */
class WorkerClient : public QObject {
    Q_OBJECT
    QML_ELEMENT

    Q_PROPERTY(State state READ state NOTIFY stateChanged)
    Q_PROPERTY(QString version READ version NOTIFY stateChanged)
    Q_PROPERTY(QStringList sandbox READ sandbox NOTIFY stateChanged)
    Q_PROPERTY(QString errorText READ errorText NOTIFY stateChanged)

public:
    enum class State {
        Stopped,
        Starting,
        Ready,
        Failed,
    };
    Q_ENUM(State)

    static constexpr int ProtocolVersion = 1;

    explicit WorkerClient(QObject *parent = nullptr);
    ~WorkerClient() override;
    Q_DISABLE_COPY_MOVE(WorkerClient)

    /** Starts the engine installed next to this application. */
    Q_INVOKABLE void start();
    /** Starts another program as the engine. For tests. */
    void start(const QString &program);

    [[nodiscard]] State state() const;
    [[nodiscard]] QString version() const;
    [[nodiscard]] QStringList sandbox() const;
    [[nodiscard]] QString errorText() const;

    void setTimeout(int milliseconds);

Q_SIGNALS:
    void stateChanged();

private:
    void readMessages();
    void handle(const QByteArray &message);
    void fail(const QString &text);
    void stop();

    QProcess m_process;
    QTimer m_timeout;
    FrameReader m_reader;
    State m_state = State::Stopped;
    QString m_version;
    QStringList m_sandbox;
    QString m_errorText;
};
