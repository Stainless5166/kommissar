#pragma once

#include "framing.h"
#include "memoryfile.h"

#include <QHash>
#include <QJsonObject>
#include <QJsonValue>
#include <QObject>
#include <QProcess>
#include <QStringList>
#include <QTimer>
#include <qqmlregistration.h>

#include <functional>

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

    /** What the engine says to a request. */
    struct Answer {
        /** Undefined if the request failed. */
        QJsonValue result;
        /** The reason given by the engine. Undefined if it stopped working. */
        QJsonValue error;
    };
    using Reply = std::function<void(const Answer &)>;

    static constexpr int ProtocolVersion = 1;

    explicit WorkerClient(QObject *parent = nullptr);
    ~WorkerClient() override;
    Q_DISABLE_COPY_MOVE(WorkerClient)

    /** Starts the engine installed next to this application. */
    Q_INVOKABLE void start();
    /** Starts another program as the engine. For tests. */
    void start(const QString &program);
    /** Starts the engine with documents, which it can use but not find by name. */
    void start(const QList<MemoryFile::Pointer> &files);

    /**
     * Asks the running engine for something. Can be called right after start().
     * stop() ends the wait. Every request is answered, unless this object is
     * stopped or destroyed.
     */
    void request(const QString &method, const QJsonObject &parameters, Reply reply);

    /** Stops the engine and forgets all requests. */
    void stop();

    [[nodiscard]] State state() const;
    [[nodiscard]] QString version() const;
    [[nodiscard]] QStringList sandbox() const;
    [[nodiscard]] QString errorText() const;

    /** How long the engine can take to start. */
    void setTimeout(int milliseconds);
    /** How long it can take for each answer. There is no limit without this. */
    void setAnswerLimit(int milliseconds);

Q_SIGNALS:
    void stateChanged();

private:
    void readMessages();
    void handle(const QByteArray &message);
    void fail(const QString &text);
    void kill();
    void run(const QString &program, const QList<MemoryFile::Pointer> &files);
    void send(const QJsonObject &message);
    /** Starts to wait for the next answer, if there is one to come. */
    void waitForAnswer();

    QProcess m_process;
    QTimer m_timeout;
    int m_startLimit = 5000;
    int m_answerLimit = 0;
    FrameReader m_reader;
    QHash<int, Reply> m_replies;
    QList<QJsonObject> m_waiting;
    int m_lastId = 1;
    State m_state = State::Stopped;
    QString m_version;
    QStringList m_sandbox;
    QString m_errorText;
};
