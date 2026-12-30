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
    /**
     * For each item, how much of it is to be removed, as Qt::CheckState.
     *
     * Separate from the items, so that a tick does not rebuild the list.
     */
    Q_PROPERTY(QList<int> ticks READ ticks NOTIFY ticksChanged)
    Q_PROPERTY(bool hasUnseenText READ hasUnseenText NOTIFY itemsChanged)
    /** Whether text on the pages that cannot be seen is to be removed. */
    Q_PROPERTY(bool removeUnseenText READ removeUnseenText WRITE setRemoveUnseenText NOTIFY ticksChanged)

    /** The text the user selected with the mouse. */
    Q_PROPERTY(QString selectedText READ selectedText NOTIFY selectionChanged)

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

    /** What stays when a text is removed. */
    enum class Part {
        Nothing,
        /** The first letter of every word. */
        Initials,
        /** The first letter of the last word. */
        LastInitial,
    };
    Q_ENUM(Part)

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
        /** The text it belongs to, for expanding it, or -1. */
        int target;
        /** Index in items. For a place that is not listed, that of its text or group. */
        int item;
        /** For hidden parts, the line of text that is there. */
        QString text;
    };

    explicit Document(QObject *parent = nullptr);

    /** Opens a local file, in place of what is open now. */
    Q_INVOKABLE void open(const QUrl &url);
    Q_INVOKABLE void close();

    /** Ticks or unticks an item with everything in it. What is not ticked stays. */
    Q_INVOKABLE void setTicked(int item, bool ticked);
    /** Lists what is in a group, or the single places of a text. */
    Q_INVOKABLE void setExpanded(int item, bool expanded);
    /** Chooses what stays of a text, or of every text in a group. */
    Q_INVOKABLE void setPart(int item, Document::Part part);
    /** Marks a text for removal wherever it occurs. */
    Q_INVOKABLE void addTerm(const QString &text);
    /** Marks a rectangle for removal, in points from the top left. */
    Q_INVOKABLE void addBox(int page, const QRectF &area);
    /** Removes an item that the user added. */
    Q_INVOKABLE void removeItem(int item);
    /** The item at a place on a page, or -1. */
    [[nodiscard]] Q_INVOKABLE int itemAt(int page, QPointF point) const;

    /** Selects the text between two points of a page, in points from the top left. */
    Q_INVOKABLE void select(int page, QPointF from, QPointF to);
    Q_INVOKABLE void clearSelection();
    /** Marks the selected text for removal, only there or wherever it occurs. */
    Q_INVOKABLE void removeSelection(bool everywhere);

    /** Makes the clean copy. */
    Q_INVOKABLE void clean(bool usePictures = false);
    /** Stops what takes long: opening, searching or cleaning. */
    Q_INVOKABLE void cancel();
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
    [[nodiscard]] QList<int> ticks() const;
    [[nodiscard]] bool hasUnseenText() const;
    [[nodiscard]] bool removeUnseenText() const;
    void setRemoveUnseenText(bool remove);
    [[nodiscard]] QString selectedText() const;
    /** One area for each line of the selected text. */
    [[nodiscard]] const QJsonArray &selectedAreas() const;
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
    void ticksChanged();
    void marksChanged();
    void selectionChanged();
    void cleaningChanged();
    void resultChanged();
    void checkChanged();
    /** Something short to tell the user. */
    void notice(const QString &text);
    void saved(const QUrl &url);

protected:
    /** Takes what the engine found. */
    void readScan(const QJsonObject &scan);

private:
    /** A text that can be removed: a finding, or one the user typed. */
    struct Target {
        QString text;
        /** For a finding, its kind. */
        QString kind;
        bool typed = false;
        /** The areas of every occurrence. */
        QList<QJsonArray> places;
        /** Whether each occurrence is to be removed. */
        QList<bool> ticked;
        Part part = Part::Nothing;
        bool expanded = false;
    };
    /** Findings that belong together, such as those about a person. */
    struct Group {
        QString name;
        QStringList sharedBy;
        QList<int> targets;
        bool expanded = true;
    };
    /** What an item in the list stands for. */
    struct Row {
        enum class Kind {
            Box,
            Group,
            Target,
            Place,
            Hidden,
        };
        Kind kind;
        /** Index of the box, group or target. */
        int index;
        int place;
    };

    [[nodiscard]] QList<int> targetsOf(const Row &row) const;
    [[nodiscard]] Qt::CheckState tickOf(const Row &row) const;
    /** Whether a place stays because it is inside a longer text that is kept. */
    [[nodiscard]] bool isProtected(const Target &target, int place) const;
    void addTarget(int index, const QString &section, int depth);
    void updateTicks();
    void load();
    void startViewer();
    /** Starts the viewer again if a page was too much for it. Others can be fine. */
    void reviveViewer();
    void setSelection(const QJsonValue &selection);
    void askForSelection();
    /** Finds a text and marks it, in all places or in those that `areas` touch. */
    void findTerm(const QString &term, const QJsonArray &areas);
    void fail(const QString &text);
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
    /** Whether the search came to its end, so that all hidden parts are known. */
    bool m_scanned = false;
    QStringList m_warnings;
    QList<Target> m_targets;
    QList<Group> m_groups;
    /** Rectangles the user drew. */
    QJsonArray m_boxes;
    QJsonArray m_hidden;
    bool m_removeUnseenText = true;

    QList<Row> m_rows;
    QList<int> m_ticks;
    QVariantList m_items;
    QList<Mark> m_marks;

    QList<QPointer<PageItem>> m_drawQueue;
    bool m_drawing = false;

    QString m_selectedText;
    QJsonArray m_selectedAreas;
    /** The request to make once the engine has answered the last one. */
    QJsonObject m_nextSelection;
    bool m_selecting = false;
    /** Whether the answer to come is still wanted. */
    bool m_keepSelection = false;

    bool m_cleaning = false;
    QString m_cleanError;
    bool m_canUsePictures = false;
    Document *m_result = nullptr;
    QStringList m_report;
    Check m_check = Check::None;
};
