#include "workerclient.h"

#include <QCoreApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QProcessEnvironment>

#include <KLocalizedString>

using namespace Qt::StringLiterals;

WorkerClient::WorkerClient(QObject *parent)
    : QObject(parent)
{
    m_timeout.setSingleShot(true);
    m_timeout.setInterval(5000);

    // The engine needs nothing from the environment.
    m_process.setProcessEnvironment(QProcessEnvironment());
    m_process.setStandardErrorFile(QProcess::nullDevice());

    connect(&m_process, &QProcess::readyReadStandardOutput, this, &WorkerClient::readMessages);
    connect(&m_process, &QProcess::started, this, [this] {
        const QJsonObject hello{
            {u"id"_s, 1}, {u"method"_s, u"hello"_s}, {u"params"_s, QJsonObject{{u"protocol"_s, ProtocolVersion}}}};
        m_process.write(frame(QJsonDocument(hello).toJson(QJsonDocument::Compact)));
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
        fail(i18nc("@info", "The engine did not answer in time."));
    });
}

WorkerClient::~WorkerClient()
{
    stop();
}

void WorkerClient::start()
{
    start(QCoreApplication::applicationDirPath() + "/kommissar"_L1);
}

void WorkerClient::start(const QString &program)
{
    stop();
    m_reader = {};
    m_version.clear();
    m_sandbox.clear();
    m_errorText.clear();
    m_state = State::Starting;
    Q_EMIT stateChanged();
    m_timeout.start();
    m_process.start(program, {u"worker"_s});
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
    m_timeout.setInterval(milliseconds);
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
    if (m_state != State::Starting) {
        return;
    }
    const QJsonObject answer = QJsonDocument::fromJson(message).object();
    const QJsonObject result = answer["result"_L1].toObject();
    if (answer["error"_L1].toString() == "unsupported_protocol"_L1) {
        fail(i18nc("@info", "The engine and the application are from different versions."));
        return;
    }
    if (answer["id"_L1].toInt() != 1 || result["protocol"_L1].toInt() != ProtocolVersion) {
        fail(i18nc("@info", "The engine sent an answer that could not be understood."));
        return;
    }
    m_timeout.stop();
    m_version = result["version"_L1].toString();
    const QJsonArray sandbox = result["sandbox"_L1].toArray();
    for (const auto &layer : sandbox) {
        m_sandbox.append(layer.toString());
    }
    m_state = State::Ready;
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
    stop();
    Q_EMIT stateChanged();
}

void WorkerClient::stop()
{
    m_timeout.stop();
    if (m_process.state() != QProcess::NotRunning) {
        const QSignalBlocker blocker(m_process);
        m_process.kill();
        m_process.waitForFinished();
    }
}
