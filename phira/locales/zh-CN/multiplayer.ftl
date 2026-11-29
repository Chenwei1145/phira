
multiplayer = 多人游戏

connect = 连接
connect-must-login = 登录后才能进入多人游戏
connect-success = 连接成功
connect-failed = 连接失败
connect-authenticate-failed = 鉴权失败
reconnect = 断线重连中…

create-room = 创建房间
create-room-success = 房间已创建
create-room-failed = 创建房间失败
create-invalid-id = 房间 ID 由不多于 20 个大小写英文字母、数字以及 -_ 组成

join-room = 加入房间
join-room-invalid-id = 无效的房间 ID
join-room-failed = 加入房间失败

leave-room = 离开房间
leave-room-failed = 离开房间失败

disconnect = 断开连接

request-start = 开始游戏
request-start-no-chart = 你还没有选择谱面
request-start-failed = 开始游戏失败

user-list = 用户列表

lock-room = { $current ->
  [true] 解锁房间
  *[other] 锁定房间
}
cycle-room = { $current ->
  [true] 循环模式
  *[other] 普通模式
}

ready = 准备
ready-failed = 准备失败

cancel-ready = 取消准备

room-id = 房间 ID：{ $id }
room-id-copy = 复制房间号
room-id-copied = 房间号已复制
panel-close = 收起
room-lobby = 多人大堂
room-lobby-hint = 创建房间，或输入朋友的房间号加入
room-chart = 已选谱面 #{ $id }
room-selecting = 等待房主选曲
room-waiting = 等待玩家准备
room-playing = 游戏进行中
room-host = 你是房主
room-player = 你是玩家
room-locked = 已锁定
room-open = 可加入
room-cycle = 循环模式
room-normal = 普通模式
user-list-count = 玩家（{ $count }）
user-list-close = 关闭

download-failed = 下载谱面失败

lock-room-failed = 锁定房间失败
cycle-room-failed = 切换房间模式失败

chat-placeholder = 说些什么…
chat-send = 发送
chat-empty = 消息不能为空
chat-sent = 已发送
chat-send-failed = 消息发送失败
chat-sending = 发送中…
chat-too-long = 消息超过 { $limit } 字节，请缩短后重试（中文通常占 3 字节）
chat-history = 房间动态
chat-history-empty = 还没有消息，房间动态和聊天将在这里显示
chat-latest = 回到最新
chat-unread = 新消息（{ $count }）

select-chart-host-only = 只有房主可以选择谱面
select-chart-local = 不能选择本地谱面
select-chart-failed = 选择谱面失败
select-chart-not-now = 你现在不能选择谱面

msg-create-room = `{ $user }` 创建了房间
msg-join-room = `{ $user }` 加入了房间
msg-leave-room = `{ $user }` 离开了房间
msg-new-host = `{ $user }` 成为了新的房主
msg-select-chart = 房主 `{ $user }` 选择了谱面 `{ $chart }` (#{ $id })
msg-game-start = 房主 `{ $user }` 开始了游戏，请其他玩家准备
msg-ready = `{ $user }` 已就绪
msg-cancel-ready = `{ $user }` 取消了准备
msg-cancel-game = `{ $user }` 取消了游戏
msg-start-playing = 游戏开始
msg-played = `{ $user }` 结束了游玩：{ $score } ({ $accuracy }){ $full-combo ->
  [true] ，全连
  *[other] {""}
}
msg-game-end = 游戏结束
msg-abort = `{ $user }` 放弃了游戏
msg-room-lock = { $lock ->
  [true] 房间已锁定
  *[other] 房间已解锁
}
msg-room-cycle = { $cycle ->
  [true] 房间已切换为循环模式
  *[other] 房间已切换为普通模式
}
