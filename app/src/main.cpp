#include "document.h"

#include <QCommandLineParser>
#include <QDir>
#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickStyle>
#include <QtQml/QQmlExtensionPlugin>

#include <KAboutData>
#include <KLocalizedQmlContext>
#include <KLocalizedString>

Q_IMPORT_QML_PLUGIN(io_github_stainless5166_kommissarPlugin)

using namespace Qt::StringLiterals;

int main(int argc, char *argv[])
{
    const QGuiApplication app(argc, argv);
    KLocalizedString::setApplicationDomain("kommissar");

    KAboutData about(u"kommissar"_s, i18nc("@title application name", "Kommissar"), QStringLiteral(KOMMISSAR_VERSION),
                     i18nc("@info", "Find and remove personal data in documents"), KAboutLicense::GPL_V3);
    about.setOrganizationDomain("stainless5166.github.io");
    about.setDesktopFileName(u"io.github.stainless5166.kommissar"_s);
    KAboutData::setApplicationData(about);

    QCommandLineParser parser;
    about.setupCommandLine(&parser);
    parser.addPositionalArgument(u"file"_s, i18nc("@info:shell", "Document to open"));
    parser.process(app);
    about.processCommandLine(&parser);

    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        QQuickStyle::setStyle(u"org.kde.desktop"_s);
    }

    QQmlApplicationEngine engine;
    engine.rootContext()->setContextObject(new KLocalizedQmlContext(&engine));
    QObject::connect(
        &engine, &QQmlApplicationEngine::objectCreationFailed, &app,
        [] {
            QCoreApplication::exit(1);
        },
        Qt::QueuedConnection);
    engine.loadFromModule("io.github.stainless5166.kommissar", "Main");
    const QStringList files = parser.positionalArguments();
    if (!files.isEmpty() && !engine.rootObjects().isEmpty()) {
        if (auto *document = engine.rootObjects().constFirst()->property("document").value<Document *>()) {
            document->open(QUrl::fromUserInput(files.constFirst(), QDir::currentPath(), QUrl::AssumeLocalFile));
        }
    }
    return QGuiApplication::exec();
}
