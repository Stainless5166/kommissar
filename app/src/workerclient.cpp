#include "workerclient.h"

#include <QCoreApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QProcessEnvironment>

#include <KLocalizedString>

#include <fcntl.h>
#include <unistd.h>

using namespace Qt::StringLiterals;

namespace {

/** The engine expects its files from here on. */
constexpr int FirstFile = 3;

/**
 * Makes sure that this process uses the descriptors the engine expects.
 *
 * Otherwise QProcess could open its own pipe there, and the file for the engine
 * would then replace it in the child.
 */
void occupyDescriptors(int count)
{
    int descriptor = 0;
    do {
        descriptor = open("/dev/null", O_RDONLY | O_CLOEXEC); // NOLINT(cppcoreguidelines-pro-type-vararg)
    } while (descriptor >= 0 && descriptor < FirstFile + count - 1);
    if (descriptor >= FirstFile + count) {
        close(descriptor);
    }
}

QString enginePath()
{
    return QCoreApplication::applicationDirPath() + "/kommissar"_L1;
}

}

WorkerClient::WorkerClient(QObject *parent)
    : QObject(parent)
{
    m_timeout.setSingleShot(true);

    // The engine needs nothing from the environment.
    m_process.setProcessEnvironment(QProcessEnvironment());
    m_process.setStandardErrorFile(QProcess::nullDevice());

    connect(&m_process, &QProcess::readyReadStandardOutput, this, &WorkerClient::readMessages);
    connect(&m_process, &QProcess::started, this, [this] {
        send({{u"id"_s, 1}, {u"method"_s, u"hello"_s}, {u"params"_s, QJsonObject{{u"protocol"_s, ProtocolVersion}}}});
    });
    connect(&m_process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            fail(i18nc("@info", "The engine program is missing or cannot be run."));
        }
    });
    connect(&m_process, &QProcess::finished, this, [this] {
        fail(i18nc("@info", "The engine stopped unexpectedly."));
    });
    connect(&m_timeout, &QTimer::timeout, this, [this] {
        fail(m_state == State::Starting ? i18nc("@info", "The engine did not answer in time.")
                                        : i18nc("@info", "This took too long, so it was stopped."));
    });
}

WorkerClient::~WorkerClient()
{
    kill();
}

void WorkerClient::start()
{
    run(enginePath(), {});
}

void WorkerClient::start(const QString &program)
{
    run(program, {});
}

void WorkerClient::start(const QList<MemoryFile::Pointer> &files)
{
    run(enginePath(), files);
}

void WorkerClient::run(const QString &program, const QList<MemoryFile::Pointer> &files)
{
    kill();
    m_replies.clear();
    m_waiting.clear();
    m_lastId = 1;
    m_reader = {};
    m_version.clear();
    m_sandbox.clear();
    m_errorText.clear();
    m_state = State::Starting;
    Q_EMIT stateChanged();
    m_timeout.start(m_startLimit);

    if (files.contains(nullptr)) {
        fail(i18nc("@info", "There is not enough memory for the document."));
        return;
    }
    QStringList arguments{u"worker"_s};
    QList<int> descriptors;
    if (!files.isEmpty()) {
        arguments << u"--files"_s << QString::number(files.size());
        occupyDescriptors(static_cast<int>(files.size()));
        // Copies above the expected range, so that none is overwritten before
        // it was moved.
        for (const auto &file : files) {
            descriptors << fcntl(file->handle(), F_DUPFD_CLOEXEC, 16); // NOLINT(cppcoreguidelines-pro-type-vararg)
        }
    }
    m_process.setChildProcessModifier([descriptors] {
        // Runs between fork and exec, where little is allowed.
        int target = FirstFile;
        for (const int descriptor : descriptors) {
            dup2(descriptor, target);
            ++target;
        }
    });
    m_process.start(program, arguments);
    for (const int descriptor : std::as_const(descriptors)) {
        close(descriptor);
    }
}

void WorkerClient::request(const QString &method, const QJsonObject &parameters, Reply reply)
{
    if (m_state == State::Failed || m_state == State::Stopped) {
        // Later, so that a reply never comes before this function returns.
        QMetaObject::invokeMethod(
            this,
            [reply = std::move(reply)] {
                reply({.result = QJsonValue::Undefined, .error = QJsonValue::Undefined});
            },
            Qt::QueuedConnection);
        return;
    }
    ++m_lastId;
    m_replies.emplace(m_lastId, std::move(reply));
    QJsonObject message{{u"id"_s, m_lastId}, {u"method"_s, method}};
    if (!parameters.isEmpty()) {
        message.insert(u"params"_s, parameters);
    }
    if (m_state == State::Ready) {
        send(message);
        // Requests are answered one after another, so an earlier one still counts.
        if (m_replies.size() == 1) {
            waitForAnswer();
        }
    } else {
        m_waiting.append(message);
    }
}

void WorkerClient::send(const QJsonObject &message)
{
    m_process.write(frame(QJsonDocument(message).toJson(QJsonDocument::Compact)));
}

void WorkerClient::waitForAnswer()
{
    if (m_replies.isEmpty() || m_answerLimit == 0) {
        m_timeout.stop();
    } else {
        m_timeout.start(m_answerLimit);
    }
}

WorkerClient::State WorkerClient::state() const
{
    return m_state;
}

QString WorkerClient::version() const
{
    return m_version;
}

QStringList WorkerClient::sandbox() const
{
    return m_sandbox;
}

QString WorkerClient::errorText() const
{
    return m_errorText;
}

void WorkerClient::setTimeout(int milliseconds)
{
    m_startLimit = milliseconds;
}

void WorkerClient::setAnswerLimit(int milliseconds)
{
    m_answerLimit = milliseconds;
}

void WorkerClient::readMessages()
{
    m_reader.append(m_process.readAllStandardOutput());
    while (const auto message = m_reader.next()) {
        handle(*message);
    }
    if (m_reader.isBroken()) {
        fail(i18nc("@info", "The engine sent an answer that could not be understood."));
    }
}

void WorkerClient::handle(const QByteArray &message)
{
    const QJsonObject answer = QJsonDocument::fromJson(message).object();
    if (m_state == State::Ready) {
        const Reply reply = m_replies.take(answer["id"_L1].toInt());
        if (!reply || answer.contains("result"_L1) == answer.contains("error"_L1)) {
            fail(i18nc("@info", "The engine sent an answer that could not be understood."));
            return;
        }
        waitForAnswer();
        reply({.result = answer["result"_L1], .error = answer["error"_L1]});
        return;
    }
    if (m_state != State::Starting) {
        return;
    }
    const QJsonObject result = answer["result"_L1].toObject();
    if (answer["error"_L1].toString() == "unsupported_protocol"_L1) {
        fail(i18nc("@info", "The engine and the application are from different versions."));
        return;
    }
    if (answer["id"_L1].toInt() != 1 || result["protocol"_L1].toInt() != ProtocolVersion) {
        fail(i18nc("@info", "The engine sent an answer that could not be understood."));
        return;
    }
    m_version = result["version"_L1].toString();
    const QJsonArray sandbox = result["sandbox"_L1].toArray();
    for (const auto &layer : sandbox) {
        m_sandbox.append(layer.toString());
    }
    m_state = State::Ready;
    const auto waiting = std::exchange(m_waiting, {});
    for (const QJsonObject &request : waiting) {
        send(request);
    }
    waitForAnswer();
    Q_EMIT stateChanged();
}

void WorkerClient::fail(const QString &text)
{
    if (m_state != State::Starting && m_state != State::Ready) {
        return;
    }
    // Set first, so that stopping the process does not report a second failure.
    m_state = State::Failed;
    m_errorText = text;
    kill();
    const auto replies = std::exchange(m_replies, {});
    m_waiting.clear();
    Q_EMIT stateChanged();
    for (const Reply &reply : replies) {
        reply({.result = QJsonValue::Undefined, .error = QJsonValue::Undefined});
    }
}

void WorkerClient::stop()
{
    kill();
    m_replies.clear();
    m_waiting.clear();
    if (m_state != State::Stopped) {
        m_state = State::Stopped;
        Q_EMIT stateChanged();
    }
}

void WorkerClient::kill()
{
    m_timeout.stop();
    if (m_process.state() != QProcess::NotRunning) {
        const QSignalBlocker blocker(m_process);
        m_process.kill();
        m_process.waitForFinished();
    }
}
