#include "texts.h"

#include <QHash>
#include <QJsonArray>

#include <KLazyLocalizedString>
#include <KLocalizedString>

using namespace Qt::StringLiterals;

namespace {

QString lookUp(const QHash<QString, KLazyLocalizedString> &texts, const QString &code)
{
    const auto text = texts.constFind(code);
    // A code from a newer engine is better shown than hidden.
    return text == texts.cend() ? code : text->toString();
}

QList<int> numbers(const QJsonValue &array)
{
    QList<int> numbers;
    for (const QJsonValue value : array.toArray()) {
        numbers.append(value.toInt());
    }
    return numbers;
}

}

QString Texts::kind(const QString &code)
{
    static const QHash<QString, KLazyLocalizedString> texts{
        {u"email"_s, kli18nc("@label kind of personal data", "Email address")},
        {u"phone"_s, kli18nc("@label kind of personal data", "Phone number")},
        {u"national_insurance"_s, kli18nc("@label kind of personal data", "National Insurance number")},
        {u"nhs_number"_s, kli18nc("@label kind of personal data", "NHS number")},
    };
    return lookUp(texts, code);
}

QString Texts::hidden(const QString &code)
{
    static const QHash<QString, KLazyLocalizedString> texts{
        {u"metadata"_s, kli18nc("@label kind of hidden part", "Document properties")},
        {u"attachment"_s, kli18nc("@label kind of hidden part", "Attached file")},
        {u"script"_s, kli18nc("@label kind of hidden part", "Script")},
        {u"bookmark"_s, kli18nc("@label kind of hidden part", "Bookmark")},
        {u"link"_s, kli18nc("@label kind of hidden part", "Link target")},
        {u"form_field"_s, kli18nc("@label kind of hidden part", "Form field")},
        {u"note"_s, kli18nc("@label kind of hidden part", "Note")},
        {u"alternative_text"_s, kli18nc("@label kind of hidden part", "Alternative text")},
        {u"layer_text"_s, kli18nc("@label kind of hidden part", "Text in a hidden layer")},
        {u"invisible_text"_s, kli18nc("@label kind of hidden part", "Invisible text")},
        {u"covered_text"_s, kli18nc("@label kind of hidden part", "Text covered by something")},
        {u"white_text"_s, kli18nc("@label kind of hidden part", "White text")},
        {u"off_page_text"_s, kli18nc("@label kind of hidden part", "Text outside the page")},
        {u"earlier_version"_s, kli18nc("@label kind of hidden part", "Earlier version")},
        {u"unused_data"_s, kli18nc("@label kind of hidden part", "Leftover data")},
    };
    return lookUp(texts, code);
}

QString Texts::error(const QJsonValue &code)
{
    if (code.isUndefined()) {
        return i18nc("@info", "The engine stopped while it worked on this document.");
    }
    if (code.toString() == "too_many_findings"_L1) {
        return i18nc("@info", "This document contains too much to show at once.");
    }
    const QJsonValue refused = code["refused"_L1];
    const QString kind = refused["kind"_L1].toString();
    if (kind == "page"_L1) {
        return i18nc("@info", "Page %1 is built in a way that cannot be edited safely.", refused["page"_L1].toInt());
    }
    static const QHash<QString, KLazyLocalizedString> texts{
        {u"damaged"_s, kli18nc("@info", "This is not a PDF document, or it is damaged.")},
        {u"encrypted"_s, kli18nc("@info", "This document is encrypted. Remove its protection first.")},
        {u"too_large"_s, kli18nc("@info", "This document is too large.")},
        {u"finding_missing"_s, kli18nc("@info", "Something that was found could not be located again.")},
        {u"bad_job"_s, kli18nc("@info", "A text to remove needs at least one letter or digit.")},
        {u"not_clean"_s, kli18nc("@info", "The copy did not pass the final check.")},
    };
    const auto text = texts.constFind(kind);
    return text == texts.cend() ? i18nc("@info", "The engine could not do this.") : text->toString();
}

QStringList Texts::report(const QJsonObject &report)
{
    QStringList lines;
    if (const int count = report["characters"_L1].toInt(); count > 0) {
        lines << i18ncp("@info", "%1 character was removed.", "%1 characters were removed.", count);
    }
    if (const int count = report["images_erased"_L1].toInt(); count > 0) {
        lines << i18ncp("@info", "%1 image was erased in part.", "%1 images were erased in part.", count);
    }
    if (const int count = report["artwork_removed"_L1].toInt(); count > 0) {
        lines << i18ncp("@info", "%1 drawing was removed.", "%1 drawings were removed.", count);
    }
    if (const auto flattened = numbers(report["flattened"_L1]); !flattened.isEmpty()) {
        lines << i18nc("@info", "Turned into pictures: pages %1.", pages(flattened));
    }
    if (const auto missing = numbers(report["pages_with_missing_content"_L1]); !missing.isEmpty()) {
        lines << i18nc("@info",
                       "Some form fields or marks could not be kept on pages %1. To keep them, print the original to a "
                       "new PDF first.",
                       pages(missing));
    }
    return lines;
}

QString Texts::pages(const QList<int> &pages)
{
    QStringList texts;
    for (const int page : pages) {
        texts << QString::number(page);
    }
    return texts.join(i18nc("separator in a list of page numbers", ", "));
}
