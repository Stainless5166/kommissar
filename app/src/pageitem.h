#pragma once

#include "document.h"

#include <QImage>
#include <QPointer>
#include <QQuickPaintedItem>
#include <qqmlregistration.h>

/** Shows one page, with marks for what will be removed and what is hidden. */
class PageItem : public QQuickPaintedItem {
    Q_OBJECT
    QML_ELEMENT

    Q_PROPERTY(Document *document READ document WRITE setDocument NOTIFY documentChanged)
    Q_PROPERTY(int page READ page WRITE setPage NOTIFY pageChanged)
    /** Whether to show hidden text in place of what covers it. */
    Q_PROPERTY(bool showHidden READ showHidden WRITE setShowHidden NOTIFY showHiddenChanged)
    /** The item to point out, or -1. */
    Q_PROPERTY(int selected READ selected WRITE setSelected NOTIFY selectedChanged)
    Q_PROPERTY(Status status READ status NOTIFY statusChanged)

public:
    enum class Status {
        Waiting,
        Shown,
        Failed,
    };
    Q_ENUM(Status)

    explicit PageItem(QQuickItem *parent = nullptr);

    void paint(QPainter *painter) override;

    [[nodiscard]] Document *document() const;
    void setDocument(Document *document);
    [[nodiscard]] int page() const;
    void setPage(int page);
    [[nodiscard]] bool showHidden() const;
    void setShowHidden(bool show);
    [[nodiscard]] int selected() const;
    void setSelected(int item);
    [[nodiscard]] Status status() const;

    /** Width of the page in pixels of the screen. */
    [[nodiscard]] int pixelWidth() const;
    /** Takes a page from the engine, or a null image if it cannot be drawn. */
    void setImage(const QImage &image);

Q_SIGNALS:
    void documentChanged();
    void pageChanged();
    void showHiddenChanged();
    void selectedChanged();
    void statusChanged();

protected:
    void geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry) override;
    void componentComplete() override;

private:
    void requestImage();
    void paintMark(QPainter *painter, const Document::Mark &mark, const QRectF &area) const;

    QPointer<Document> m_document;
    int m_page = 0;
    bool m_showHidden = false;
    int m_selected = -1;
    Status m_status = Status::Waiting;
    QImage m_image;
};
