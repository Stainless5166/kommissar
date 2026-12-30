#pragma once

#include "memoryfile.h"
#include "workerclient.h"

#include <QImage>
#include <QJsonArray>
#include <QObject>
#include <QPointer>
#include <QRectF>
#include <QUrl>
#include <QVariantList>
#include <qqmlregistration.h>

class PageItem;

/**
 * An open document: what is in it, what the user wants removed, and the clean
 * copy made from that, which is a Document as well.
 *
 * All content comes from the engine. This class only passes the file on.
 */
class Document : public QObject {
    Q_OBJECT
    QML_ELEMENT

    Q_PROPERTY(State state READ state NOTIFY stateChanged)
    Q_PROPERTY(QString errorText READ errorText NOTIFY stateChanged)
    Q_PROPERTY(QString name READ name NOTIFY stateChanged)
    /** Width and height of every page, in points. */
    Q_PROPERTY(QVariantList pages READ pages NOTIFY stateChanged)
    /** Whether the search for personal data and hidden parts still runs. */
    Q_PROPERTY(bool scanning READ isScanning NOTIFY scanningChanged)
    /** What nobody looked at, as sentences. */
    Q_PROPERTY(QStringList warnings READ warnings NOTIFY scanningChanged)
    /** Everything to show in the list next to the pages, sorted by section. */
    Q_PROPERTY(QVariantList items READ items NOTIFY itemsChanged)
    /** Whether each finding is to be removed. */
    Q_PROPERTY(QList<bool> accepted READ accepted NOTIFY acceptedChanged)
    Q_PROPERTY(bool hasUnseenText READ hasUnseenText NOTIFY itemsChanged)
    /** Whether text on the pages that cannot be seen is to be removed. */
    Q_PROPERTY(bool removeUnseenText READ removeUnseenText WRITE setRemoveUnseenText NOTIFY acceptedChanged)

    Q_PROPERTY(bool cleaning READ isCleaning NOTIFY cleaningChanged)
    /** Why there is no clean copy. */
    Q_PROPERTY(QString cleanError READ cleanError NOTIFY cleaningChanged)
    /** Whether turning pages into pictures would help. */
    Q_PROPERTY(bool canUsePictures READ canUsePictures NOTIFY cleaningChanged)
    /** The clean copy, or null. */
    Q_PROPERTY(Document *result READ result NOTIFY resultChanged)

    /** For a clean copy: what was done to it. */
    Q_PROPERTY(QStringList report READ report CONSTANT)
    Q_PROPERTY(Check check READ check NOTIFY checkChanged)

public:
    enum class State {
        Empty,
        Loading,
        Ready,
        Failed,
    };
    Q_ENUM(State)

    /** The search of a clean copy for everything that had to go. */
    enum class Check {
        None,
        Running,
        Passed,
        Failed,
    };
    Q_ENUM(Check)

    /** Something to draw over a page. */
    struct Mark {
        enum class Kind {
            Removed,
            Kept,
            Hidden,
        };
        Kind kind;
        int page;
        QRectF area;
        /** Index in items. */
        int item;
        /** For hidden parts, the line of text that is there. */
        QString text;
    };

    explicit Document(QObject *parent = nullptr);

    /** Opens a local file, in place of what is open now. */
    Q_INVOKABLE void open(const QUrl &url);
    Q_INVOKABLE void close();

    Q_INVOKABLE void setAccepted(int finding, bool accepted);
    /** Marks a text for removal wherever it occurs. */
    Q_INVOKABLE void addTerm(const QString &text);
    /** Marks a rectangle for removal, in points from the top left. */
    Q_INVOKABLE void addBox(int page, const QRectF &area);
    /** Removes an item that the user added. */
    Q_INVOKABLE void removeItem(int item);
    /** The item at a place on a page, or -1. */
    [[nodiscard]] Q_INVOKABLE int itemAt(int page, QPointF point) const;

    /** Makes the clean copy. */
    Q_INVOKABLE void clean(bool usePictures = false);
    Q_INVOKABLE void discardResult();
    /** Saves this document. For a clean copy that passed its check. */
    Q_INVOKABLE void save(const QUrl &url);

    [[nodiscard]] State state() const;
    [[nodiscard]] QString errorText() const;
    [[nodiscard]] QString name() const;
    [[nodiscard]] QVariantList pages() const;
    [[nodiscard]] bool isScanning() const;
    [[nodiscard]] QStringList warnings() const;
    [[nodiscard]] QVariantList items() const;
    [[nodiscard]] QList<bool> accepted() const;
    [[nodiscard]] bool hasUnseenText() const;
    [[nodiscard]] bool removeUnseenText() const;
    void setRemoveUnseenText(bool remove);
    [[nodiscard]] bool isCleaning() const;
    [[nodiscard]] QString cleanError() const;
    [[nodiscard]] bool canUsePictures() const;
    [[nodiscard]] Document *result() const;
    [[nodiscard]] QStringList report() const;
    [[nodiscard]] Check check() const;

    [[nodiscard]] const QList<Mark> &marks() const;
    /** Has a page drawn. The item gets it with PageItem::setImage(). */
    void draw(PageItem *item);

Q_SIGNALS:
    void stateChanged();
    void scanningChanged();
    void itemsChanged();
    void acceptedChanged();
    void marksChanged();
    void cleaningChanged();
    void resultChanged();
    void checkChanged();
    /** Something short to tell the user. */
    void notice(const QString &text);
    void saved(const QUrl &url);

private:
    void load();
    void fail(const QString &text);
    void readScan(const QJsonObject &scan);
    void updateItems();
    void updateMarks();
    void drawNext();
    void showPage(const QPointer<PageItem> &item, const WorkerClient::Answer &answer);
    [[nodiscard]] QJsonObject job(bool usePictures) const;
    void finishCleaning(const MemoryFile::Pointer &copy, const QJsonObject &job, const WorkerClient::Answer &answer);

    // Drawing and searching take turns with nothing else, so that pages appear
    // while the scan still runs.
    WorkerClient m_viewer;
    WorkerClient m_scanner;
    WorkerClient m_cleaner;

    MemoryFile::Pointer m_file;
    MemoryFile::Pointer m_pixels;
    QString m_path;
    QString m_name;
    State m_state = State::Empty;
    QString m_errorText;
    QVariantList m_pages;

    bool m_scanning = false;
    QStringList m_warnings;
    QJsonArray m_findings;
    QJsonArray m_hidden;
    QList<bool> m_accepted;
    bool m_removeUnseenText = true;

    /** What the user added: a text with its places, or a box. */
    struct Addition {
        QString text;
        int count = 0;
        QJsonArray areas;
    };
    QList<Addition> m_additions;

    QVariantList m_items;
    QList<Mark> m_marks;

    QList<QPointer<PageItem>> m_drawQueue;
    bool m_drawing = false;

    bool m_cleaning = false;
    QString m_cleanError;
    bool m_canUsePictures = false;
    Document *m_result = nullptr;
    QStringList m_report;
    Check m_check = Check::None;
};
