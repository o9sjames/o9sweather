-- KOReader plugin: Dayuan 7-day weather dashboard with RTC auto-wakeup.
-- Uses KOReader's native NetworkMgr, ImageWidget, Device.wakeup_mgr, and UIManager:suspend()
-- so MT8113 Kobo Clara Colour frontlight, Wi-Fi, and deep sleep are handled cleanly.

local Device = require("device")
local Geom = require("ui/geometry")
local GestureRange = require("ui/gesturerange")
local ImageWidget = require("ui/widget/imagewidget")
local InfoMessage = require("ui/widget/infomessage")
local InputContainer = require("ui/widget/container/inputcontainer")
local NetworkMgr = require("ui/network/manager")
local Screen = Device.screen
local UIManager = require("ui/uimanager")
local WidgetContainer = require("ui/widget/container/widgetcontainer")
local logger = require("logger")
local _ = require("gettext")

local IMG_URL = "https://o9sjames.github.io/o9sweather/assets/kobo-dayuan.png"
local WORK_DIR = "/mnt/onboard/.adds/weather"
local LOCAL_IMG = WORK_DIR .. "/dayuan.png"
local TMP_IMG = "/tmp/kobo-dayuan.png"
local SETTING_INTERVAL = "o9sweather_interval_seconds"
local DEFAULT_INTERVAL = 1800 -- 30 minutes

local WeatherDashboardWidget = InputContainer:extend{
    on_exit = nil,
}

function WeatherDashboardWidget:init()
    -- Tap anywhere on screen to exit dashboard mode and return to KOReader.
    self.dimen = Geom:new{ w = Screen:getWidth(), h = Screen:getHeight() }
    self.ges_events = {
        TapExit = {
            GestureRange:new{
                ges = "tap",
                range = self.dimen,
            },
        },
    }
    self:_buildImage(LOCAL_IMG)
end

function WeatherDashboardWidget:_buildImage(img_path)
    -- Render cached image if present; otherwise show loading placeholder.
    local fd = io.open(img_path, "rb")
    if fd then
        fd:close()
        self[1] = ImageWidget:new{
            file = img_path,
            width = Screen:getWidth(),
            height = Screen:getHeight(),
            scale_factor = 0,
        }
    else
        self[1] = InfoMessage:new{
            text = _("正在下載桃園大園區天氣看板...\n點擊螢幕可隨時返回閱讀"),
        }
    end
end

function WeatherDashboardWidget:reloadImage()
    if self[1] and self[1].free then
        self[1]:free()
    end
    self:_buildImage(LOCAL_IMG)
    UIManager:setDirty(self, "full")
end

function WeatherDashboardWidget:onTapExit()
    if self.on_exit then
        self.on_exit()
    end
    return true
end

local O9sWeather = WidgetContainer:extend{
    name = "o9sweather",
    is_doc_only = false,
    is_active = false,
    dashboard_widget = nil,
    saved_screensaver_type = nil,
    saved_screensaver_show_message = nil,
    wakeup_callback = nil,
}

function O9sWeather:init()
    self.ui.menu:registerToMainMenu(self)
    self.wakeup_callback = function()
        self:_onRtcWakeup()
    end
end

function O9sWeather:getIntervalSeconds()
    return G_reader_settings:readSetting(SETTING_INTERVAL) or DEFAULT_INTERVAL
end

function O9sWeather:addToMainMenu(menu_items)
    -- Register under KOReader Tools menu.
    menu_items.o9sweather = {
        text = _("大園天氣看板 (自動喚醒)"),
        sorting_hint = "tools",
        sub_item_table = {
            {
                text = _("啟動自動天氣看板"),
                callback = function()
                    self:startDashboard()
                end,
            },
            {
                text = _("更新間隔：30 分鐘"),
                checked_func = function()
                    return self:getIntervalSeconds() == 1800
                end,
                callback = function()
                    G_reader_settings:saveSetting(SETTING_INTERVAL, 1800)
                end,
            },
            {
                text = _("更新間隔：5 分鐘 (測試用)"),
                checked_func = function()
                    return self:getIntervalSeconds() == 300
                end,
                callback = function()
                    G_reader_settings:saveSetting(SETTING_INTERVAL, 300)
                end,
            },
        },
    }
end

function O9sWeather:_downloadLatestImage()
    -- Ensure directory exists and download PNG atomically via wget.
    os.execute("mkdir -p " .. WORK_DIR)
    local cmd = string.format(
        'wget -q -O "%s" "%s" && mv "%s" "%s"',
        TMP_IMG, IMG_URL, TMP_IMG, LOCAL_IMG
    )
    local rc = os.execute(cmd)
    return rc == 0 or rc == true
end

function O9sWeather:_scheduleNextAndSuspend()
    if not self.is_active then
        return
    end
    local interval = self:getIntervalSeconds()
    if Device.wakeup_mgr then
        Device.wakeup_mgr:removeTasks(nil, self.wakeup_callback)
        Device.wakeup_mgr:addTask(interval, self.wakeup_callback)
    end
    -- Wait 2 seconds so E-Ink full refresh completes before suspending.
    UIManager:scheduleIn(2, self._doSuspend, self)
end

function O9sWeather:_doSuspend()
    if not self.is_active then
        return
    end
    -- Turn off Wi-Fi before suspend to maximize battery life.
    if NetworkMgr:isWifiOn() then
        NetworkMgr:disableWifi()
    end
    UIManager:suspend()
end

function O9sWeather:_fetchAndRefresh()
    if not self.is_active then
        return
    end
    local function do_fetch()
        if not self.is_active then
            return
        end
        if self:_downloadLatestImage() then
            if self.dashboard_widget then
                self.dashboard_widget:reloadImage()
            end
        else
            logger.warn("O9sWeather: failed to download latest weather PNG")
        end
        self:_scheduleNextAndSuspend()
    end

    if NetworkMgr:isOnline() then
        do_fetch()
    else
        NetworkMgr:turnOnWifiAndWaitForConnection(function()
            do_fetch()
        end)
    end
end

function O9sWeather:_onRtcWakeup()
    if not self.is_active then
        return
    end
    logger.info("O9sWeather: RTC wakeup triggered")
    self:_fetchAndRefresh()
end

function O9sWeather:startDashboard()
    if self.is_active then
        return
    end
    self.is_active = true

    -- Temporarily disable KOReader screensaver and its "Sleeping" banner while in dashboard mode.
    self.saved_screensaver_type = G_reader_settings:readSetting("screensaver_type")
    self.saved_screensaver_show_message = G_reader_settings:readSetting("screensaver_show_message")
    G_reader_settings:saveSetting("screensaver_type", "disable")
    G_reader_settings:makeFalse("screensaver_show_message")

    self.dashboard_widget = WeatherDashboardWidget:new{
        on_exit = function()
            self:stopDashboard()
        end,
    }
    UIManager:show(self.dashboard_widget, "full")
    UIManager:nextTick(function()
        self:_fetchAndRefresh()
    end)
end

function O9sWeather:stopDashboard()
    if not self.is_active then
        return
    end
    self.is_active = false

    UIManager:unschedule(self._doSuspend, self)
    if Device.wakeup_mgr then
        Device.wakeup_mgr:removeTasks(nil, self.wakeup_callback)
    end
    if self.saved_screensaver_type ~= nil then
        G_reader_settings:saveSetting("screensaver_type", self.saved_screensaver_type)
        self.saved_screensaver_type = nil
    end
    if self.saved_screensaver_show_message ~= nil then
        G_reader_settings:saveSetting("screensaver_show_message", self.saved_screensaver_show_message)
        self.saved_screensaver_show_message = nil
    end
    if self.dashboard_widget then
        UIManager:close(self.dashboard_widget)
        self.dashboard_widget = nil
    end
end

return O9sWeather
