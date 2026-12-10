import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "BriefModel.js" as Model

BarWidget {
  id: root
  moduleName: "mtd3v.omafeeds"

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  // State hydrated from ~/.local/state/omafeeds/bar-status.json (overridable via --set for look checks)
  property int unreadCount: 0
  property int breakingCount: 0
  property bool hasBreaking: false
  property string updatedAtIso: ""
  property var stories: []
  property bool _statusLoadedOnce: false

  property bool popupOpen: false
  property bool popupPinned: false

  function close() {
    hoverOpenTimer.stop()
    hoverCloseTimer.stop()
    popupOpen = false
    popupPinned = false
  }

  function applyRawStatus(raw) {
    var parsed = Model.parseStatusJson(raw)
    root.unreadCount = parsed.unreadCount
    root.breakingCount = parsed.breakingCount
    root.hasBreaking = parsed.hasBreaking
    root.updatedAtIso = parsed.updatedAt
    root.stories = parsed.stories
  }

  function openArticle(rawId) {
    var articleId = Model.parseArticleId(rawId)
    if (articleId <= 0 || !root.bar) return
    root.close()
    root.bar.run("omafeeds open --article " + String(articleId))
  }

  function openOmafeeds(extraArg) {
    if (!root.bar) return
    root.close()
    if (extraArg === "briefing") {
      root.bar.run("omafeeds open --briefing")
    } else {
      root.bar.run("omafeeds open")
    }
  }

  function triggerSync() {
    if (!root.bar) return
    root.bar.run("omafeeds sync")
  }

  function formattedUpdatedTime() {
    if (!root.updatedAtIso) return strings.t("footer.notSynced")
    var dt = new Date(root.updatedAtIso)
    if (isNaN(dt.getTime())) return strings.t("footer.notSynced")
    var loc = Qt.locale(Commons.I18n.formatLocale)
    return strings.t("footer.updated").arg(dt.toLocaleTimeString(loc, Locale.ShortFormat))
  }

  readonly property string barBadgeLabel: {
    var glyph = "\u{F0395}"
    if (root.bar && root.bar.vertical) return glyph
    if (root.unreadCount <= 0) return glyph
    var num = root.unreadCount > 99 ? "99+" : Commons.I18n.formatNumber(root.unreadCount)
    return glyph + " " + num
  }

  readonly property string safeTooltip: {
    if (root.popupOpen) return ""
    var raw
    if (root.hasBreaking && root.breakingCount > 0) {
      raw = strings.tn("tooltip.breaking", root.breakingCount)
        .arg(Commons.I18n.formatNumber(root.breakingCount))
        .arg(Commons.I18n.formatNumber(root.unreadCount))
    } else if (root.unreadCount > 0) {
      raw = strings.tn("tooltip.unread", root.unreadCount)
        .arg(Commons.I18n.formatNumber(root.unreadCount))
    } else {
      raw = strings.t("tooltip.caughtUp")
    }
    return Model.sanitizePlain(raw, 120)
  }

  Commons.Translations {
    id: strings
    directory: Qt.resolvedUrl("i18n")
  }

  FileView {
    id: statusFile
    path: {
      var xdg = Quickshell.env("XDG_STATE_HOME")
      var base = xdg && xdg.length > 0 ? xdg : (Quickshell.env("HOME") + "/.local/state")
      return base + "/omafeeds/bar-status.json"
    }
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: {
      root._statusLoadedOnce = true
      root.applyRawStatus(text())
    }
    onLoadFailed: {
      if (root._statusLoadedOnce) root.applyRawStatus("")
    }
  }

  // Single-shot startup reload to avoid any shell-boot race on initial FileView read.
  Timer {
    id: startupReload
    interval: 1500
    running: true
    repeat: false
    onTriggered: statusFile.reload()
  }

  Timer {
    id: hoverOpenTimer
    interval: 220
    repeat: false
    onTriggered: {
      if (button.tooltipHovered && !root.popupOpen) {
        root.popupPinned = false
        root.popupOpen = true
      }
    }
  }

  Timer {
    id: hoverCloseTimer
    interval: 260
    repeat: false
    onTriggered: {
      if (!root.popupPinned && !button.tooltipHovered && !popup.containsMouse) {
        root.popupOpen = false
      }
    }
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.barBadgeLabel
    active: root.hasBreaking
    dimmed: root.unreadCount === 0 && !root.hasBreaking
    tooltipText: root.safeTooltip

    onTooltipHoveredChanged: {
      if (tooltipHovered) {
        hoverCloseTimer.stop()
        if (!root.popupOpen) hoverOpenTimer.restart()
      } else {
        hoverOpenTimer.stop()
        if (root.popupOpen && !root.popupPinned && !popup.containsMouse) {
          hoverCloseTimer.restart()
        }
      }
    }

    onPressed: function(mouseButton) {
      hoverOpenTimer.stop()
      hoverCloseTimer.stop()
      if (mouseButton === Qt.RightButton) {
        root.openOmafeeds("briefing")
      } else if (root.popupOpen && root.popupPinned) {
        root.close()
      } else {
        root.popupPinned = true
        root.popupOpen = true
      }
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    triggerMode: root.popupPinned ? "click" : "hover"
    contentWidth: popup.fittedContentWidth(Style.space(380))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    onContainsMouseChanged: {
      if (containsMouse) {
        hoverCloseTimer.stop()
      } else if (root.popupOpen && !root.popupPinned && !button.tooltipHovered) {
        hoverCloseTimer.restart()
      }
    }

    Column {
      id: column
      width: parent.width
      spacing: Style.space(8)

      // Header row
      Row {
        id: headerRow
        width: parent.width
        spacing: Style.space(8)

        Column {
          width: parent.width - headerActions.implicitWidth - Style.space(8)
          spacing: Style.space(2)
          anchors.verticalCenter: parent.verticalCenter

          Row {
            spacing: Style.space(6)

            PlainText {
              text: "\u{F0395}"
              color: root.hasBreaking ? Commons.Color.urgent : Commons.Color.accent
              font.pixelSize: Style.font.subtitle
              anchors.verticalCenter: parent.verticalCenter
            }

            PlainText {
              text: strings.t("title")
              color: Commons.Color.popups.text
              font.pixelSize: Style.font.subtitle
              font.bold: true
              anchors.verticalCenter: parent.verticalCenter
            }
          }

          PlainText {
            width: parent.width
            elide: Text.ElideRight
            font.pixelSize: Style.font.caption
            color: root.hasBreaking
              ? Commons.Color.urgent
              : Qt.darker(Commons.Color.popups.text, 1.35)
            text: {
              if (root.hasBreaking && root.breakingCount > 0) {
                return strings.tn("header.breaking", root.breakingCount)
                  .arg(Commons.I18n.formatNumber(root.breakingCount))
                  + " \u00b7 "
                  + strings.tn("header.unread", root.unreadCount)
                    .arg(Commons.I18n.formatNumber(root.unreadCount))
              }
              if (root.unreadCount > 0) {
                return strings.tn("header.unread", root.unreadCount)
                  .arg(Commons.I18n.formatNumber(root.unreadCount))
              }
              return strings.t("header.caughtUp")
            }
          }
        }

        Row {
          id: headerActions
          spacing: Style.space(4)
          anchors.verticalCenter: parent.verticalCenter

          Button {
            iconText: "\u{F0450}"
            foreground: Commons.Color.popups.text
            horizontalPadding: Style.space(8)
            verticalPadding: Style.space(5)
            onClicked: root.triggerSync()
          }

          Button {
            text: strings.t("action.open")
            foreground: Commons.Color.popups.text
            horizontalPadding: Style.space(10)
            verticalPadding: Style.space(5)
            onClicked: root.openOmafeeds("")
          }
        }
      }

      PanelSeparator {
        width: parent.width
        foreground: Commons.Color.popups.text
      }

      // Empty state
      Column {
        width: parent.width
        spacing: Style.space(4)
        visible: root.stories.length === 0
        topPadding: Style.space(10)
        bottomPadding: Style.space(10)

        PlainText {
          width: parent.width
          horizontalAlignment: Text.AlignHCenter
          text: strings.t("empty.title")
          color: Commons.Color.popups.text
          font.pixelSize: Style.font.body
          font.bold: true
        }

        PlainText {
          width: parent.width
          horizontalAlignment: Text.AlignHCenter
          wrapMode: Text.Wrap
          text: strings.t("empty.subtitle")
          color: Qt.darker(Commons.Color.popups.text, 1.45)
          font.pixelSize: Style.font.caption
        }
      }

      // Top 5 briefing story cards
      Column {
        width: parent.width
        spacing: Style.space(6)
        visible: root.stories.length > 0

        Repeater {
          model: root.stories

          BorderSurface {
            id: storyCard
            required property var modelData
            width: parent.width
            implicitHeight: cardCol.implicitHeight + Style.space(16)
            height: implicitHeight
            radius: Style.spacing.labelGap
            color: cardArea.containsMouse
              ? Style.hoverFillFor(Commons.Color.popups.text, Commons.Color.accent)
              : Style.normalFillFor(Commons.Color.popups.text, Commons.Color.accent)
            borderSpec: Border.controlSpec(
              cardArea.containsMouse ? "hover" : "normal",
              Commons.Color.popups.text,
              Commons.Color.accent
            )

            Behavior on color {
              ColorAnimation {
                duration: Style.duration(140)
                easing.type: Easing.OutCubic
              }
            }

            Column {
              id: cardCol
              anchors.left: parent.left
              anchors.right: parent.right
              anchors.verticalCenter: parent.verticalCenter
              anchors.margins: Style.space(9)
              spacing: Style.space(3)

              // Metadata row: status dot, source, time, merged count pill
              Item {
                width: parent.width
                height: Math.max(metaLeft.implicitHeight, mergedBadge.implicitHeight)

                Row {
                  id: metaLeft
                  spacing: Style.space(5)
                  anchors.left: parent.left
                  anchors.right: mergedBadge.visible ? mergedBadge.left : parent.right
                  anchors.rightMargin: mergedBadge.visible ? Style.space(6) : 0
                  anchors.verticalCenter: parent.verticalCenter

                  Rectangle {
                    width: Style.space(6)
                    height: Style.space(6)
                    radius: width / 2
                    visible: storyCard.modelData.isUnread
                    color: storyCard.modelData.isBreaking
                      ? Commons.Color.urgent
                      : Commons.Color.accent
                    anchors.verticalCenter: parent.verticalCenter
                  }

                  PlainText {
                    text: storyCard.modelData.sourceName
                    color: Commons.Color.accent
                    font.pixelSize: Style.font.caption
                    font.bold: true
                    elide: Text.ElideRight
                    width: Math.min(implicitWidth, parent.width * 0.65)
                    anchors.verticalCenter: parent.verticalCenter
                  }

                  PlainText {
                    visible: storyCard.modelData.publishedLabel !== ""
                    text: "\u00b7 " + storyCard.modelData.publishedLabel
                    color: Qt.darker(Commons.Color.popups.text, 1.55)
                    font.pixelSize: Style.font.caption
                    elide: Text.ElideRight
                    anchors.verticalCenter: parent.verticalCenter
                  }
                }

                Rectangle {
                  id: mergedBadge
                  visible: storyCard.modelData.extraSources > 0
                  anchors.right: parent.right
                  anchors.verticalCenter: parent.verticalCenter
                  radius: Style.space(4)
                  color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.16)
                  implicitWidth: mergedText.implicitWidth + Style.space(10)
                  implicitHeight: mergedText.implicitHeight + Style.space(4)

                  PlainText {
                    id: mergedText
                    anchors.centerIn: parent
                    text: strings.tn("story.merged", storyCard.modelData.extraSources)
                      .arg(Commons.I18n.formatNumber(storyCard.modelData.extraSources))
                    color: Commons.Color.accent
                    font.pixelSize: Style.font.caption
                    font.bold: true
                  }
                }
              }

              // Headline
              PlainText {
                width: parent.width
                text: storyCard.modelData.headline
                color: Commons.Color.popups.text
                font.pixelSize: Style.font.bodySmall
                font.bold: true
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
              }

              // Compact summary
              PlainText {
                width: parent.width
                visible: storyCard.modelData.summary !== ""
                text: storyCard.modelData.summary
                color: Qt.darker(Commons.Color.popups.text, 1.35)
                font.pixelSize: Style.font.caption
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
              }
            }

            MouseArea {
              id: cardArea
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: root.openArticle(storyCard.modelData.articleId)
            }
          }
        }
      }

      PanelSeparator {
        width: parent.width
        foreground: Commons.Color.popups.text
      }

      // Footer row
      Item {
        width: parent.width
        height: Math.max(footerTime.implicitHeight, fullBriefBtn.implicitHeight)

        PlainText {
          id: footerTime
          anchors.left: parent.left
          anchors.verticalCenter: parent.verticalCenter
          text: root.formattedUpdatedTime()
          color: Qt.darker(Commons.Color.popups.text, 1.55)
          font.pixelSize: Style.font.caption
        }

        Button {
          id: fullBriefBtn
          anchors.right: parent.right
          anchors.verticalCenter: parent.verticalCenter
          text: strings.t("action.fullBrief")
          foreground: Commons.Color.popups.text
          horizontalPadding: Style.space(10)
          verticalPadding: Style.space(4)
          onClicked: root.openOmafeeds("briefing")
        }
      }
    }
  }
}
