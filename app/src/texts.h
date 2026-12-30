#pragma once

#include <QJsonObject>
#include <QJsonValue>
#include <QString>
#include <QStringList>

/** Words for what the engine reports in codes. */
namespace Texts {

/** A kind of personal data. */
[[nodiscard]] QString kind(const QString &code);
/** A kind of hidden part. */
[[nodiscard]] QString hidden(const QString &code);
/** Why a request failed. */
[[nodiscard]] QString error(const QJsonValue &code);
/** What was done to a document, as separate sentences. */
[[nodiscard]] QStringList report(const QJsonObject &report);
/** Page numbers, such as "1, 2, 5". */
[[nodiscard]] QString pages(const QList<int> &pages);

}
