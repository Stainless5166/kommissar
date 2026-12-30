#pragma once

#include <QByteArray>
#include <QFile>
#include <QList>
#include <QTemporaryDir>

/** Small documents for the tests. All persons are invented. */
namespace TestPdf {

/** A document from its objects. The first is the catalog, the last the information. */
inline QByteArray build(const QList<QByteArray> &objects)
{
    QByteArray pdf = "%PDF-1.7\n";
    QByteArray table = "0000000000 65535 f \n";
    int number = 0;
    for (const QByteArray &object : objects) {
        table += QByteArray::number(pdf.size()).rightJustified(10, '0') + " 00000 n \n";
        pdf += QByteArray::number(++number) + " 0 obj\n" + object + "\nendobj\n";
    }
    const QByteArray start = QByteArray::number(pdf.size());
    const QByteArray size = QByteArray::number(number + 1);
    return pdf + "xref\n0 " + size + '\n' + table + "trailer\n<</Root 1 0 R/Info " + QByteArray::number(number)
        + " 0 R/Size " + size + ">>\nstartxref\n" + start + "\n%%EOF\n";
}

inline QByteArray stream(const QByteArray &data)
{
    return "<</Length " + QByteArray::number(data.size()) + ">>\nstream\n" + data + "\nendstream";
}

/** A letter with personal data, a failed redaction, a note and an author. */
inline QByteArray letter()
{
    return build({
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        QByteArray("<</Type/Page/Parent 2 0 R/MediaBox[0 0 420 595]/Contents 4 0 R/Annots[6 0 R]")
            + "/Resources<</Font<</F 5 0 R/B 7 0 R>>>>>>",
        stream("BT /B 18 Tf 50 530 Td (Harbour Clinic) Tj /F 11 Tf 0 -40 Td (Dear Zebedee Quill,) Tj "
               "0 -30 Td (we could not reach you on 01632 960123, so we are writing) Tj "
               "0 -16 Td (to z.quill@example.org instead.) Tj "
               "0 -30 Td (Your NHS number is 943 476 5919.) Tj "
               "0 -30 Td (Your doctor is Prudence Wellbeloved.) Tj "
               "0 -100 Td (Signed for Zebedee Quill) Tj ET\n"
               "119 380 118 15 re f 0.2 0.3 0.7 rg 75 220 120 40 re f\n"
               "1 g BT /F 9 Tf 50 60 Td (draft by P. Ghostley) Tj ET"),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        "<</Type/Annot/Subtype/Text/Rect[360 500 380 520]/T(Reception)/Contents(Patient owes 40 pounds)>>",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>",
        "<</Author(Dr Infoworth)/Title(Letter)>>",
    });
}

/** Writes a document into the folder and returns its path. */
inline QString write(const QTemporaryDir &folder, const QByteArray &pdf)
{
    QFile file(folder.filePath(QStringLiteral("letter.pdf")));
    return file.open(QIODevice::WriteOnly) && file.write(pdf) == pdf.size() ? file.fileName() : QString();
}

}
