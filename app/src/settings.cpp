#include "settings.h"

#include <QCoreApplication>
#include <QHash>
#include <QJsonDocument>
#include <QJsonObject>

#include <KLazyLocalizedString>
#include <KLocalizedString>

using namespace Qt::StringLiterals;

Settings::Settings(QObject *parent)
    : QObject(parent)
{
    connect(&m_process, &QProcess::finished, this, [this](int code, QProcess::ExitStatus status) {
        finish(status == QProcess::NormalExit && code == 0);
    });
    connect(&m_process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            finish(false);
        }
    });
}

Settings::~Settings()
{
    // Never stopped halfway, because it may be writing.
    m_process.disconnect(this);
    m_process.waitForFinished(2000);
}

void Settings::load()
{
    run(u"--json"_s, {});
}

void Settings::saveOcr(const QVariantMap &ocr)
{
    QVariantMap config = m_config;
    config[u"ocr"_s] = ocr;
    run(u"--set-json"_s, QJsonDocument(QJsonObject::fromVariantMap(config)).toJson(QJsonDocument::Compact));
}

void Settings::run(const QString &option, const QByteArray &input)
{
    if (m_process.state() != QProcess::NotRunning) {
        m_process.waitForFinished();
    }
    m_process.start(QCoreApplication::applicationDirPath() + "/kommissar"_L1, {u"config"_s, option});
    m_process.write(input);
    m_process.closeWriteChannel();
}

void Settings::finish(bool succeeded)
{
    const QJsonObject answer = QJsonDocument::fromJson(m_process.readAllStandardOutput()).object();
    if (succeeded && answer["config"_L1].isObject()) {
        m_config = answer["config"_L1].toObject().toVariantMap();
        m_status = answer["ocr_status"_L1].toString();
        m_errorText.clear();
    } else {
        m_errorText = i18nc("@info", "The settings cannot be read or saved. %1",
                            QString::fromUtf8(m_process.readAllStandardError()).trimmed());
    }
    Q_EMIT changed();
}

QVariantMap Settings::ocr() const
{
    return m_config[u"ocr"_s].toMap();
}

QString Settings::ocrStatus() const
{
    static const QHash<QString, KLazyLocalizedString> texts{
        {u"off"_s, kli18nc("@info", "Text in pictures is not read.")},
        {u"not_built"_s, kli18nc("@info", "The settings are complete, but this version cannot use them yet.")},
        {u"program_missing"_s, kli18nc("@info", "This program is not installed.")},
        {u"bad_settings"_s, kli18nc("@info", "Something is missing, or the connection would not be encrypted.")},
    };
    const auto text = texts.constFind(m_status);
    return text == texts.cend() ? m_status : text->toString();
}

QString Settings::errorText() const
{
    return m_errorText;
}
