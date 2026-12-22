# Viewing and listening to message media: the picture, video and audio
# windows, the profile picture viewer, saving and opening files outside
# Lingram, the voice message player and recorder, and audio devices.

## Opening a message's media. $kind is one of: photo, video, gif, music,
## voice (a voice message), round (a round video message), document.

media-nothing-to-open = This message has nothing to open
media-download-in-progress = { $kind ->
    [photo] Photo download is already in progress
    [video] Video download is already in progress
    [gif] GIF download is already in progress
    [music] Music download is already in progress
    [voice] Voice message download is already in progress
    [round] Round message download is already in progress
   *[document] Document download is already in progress
}
# Said when a download is asked for again while it is under way. $state
# is the sentence above, $progress how far it has come.
media-download-progress = { $state }. { $progress }
# Said after media-download-in-progress or media-downloading: what the
# download will do when it is done.
media-download-pending-open = It opens when the download is done
media-download-pending-save = The save dialog opens when the download is done
media-download-pending-play = It plays when the download is done
media-downloading = { $kind ->
    [photo] Downloading photo
    [video] Downloading video
    [gif] Downloading GIF
    [music] Downloading music
    [voice] Downloading voice message
    [round] Downloading round message
   *[document] Downloading document
}
media-download-failed = { $kind ->
    [photo] Could not download the photo
    [video] Could not download the video
    [gif] Could not download the GIF
    [music] Could not download the music
    [voice] Could not download the voice message
    [round] Could not download the round message
   *[document] Could not download the document
}
media-unavailable = { $kind ->
    [photo] The photo is unavailable
    [video] The video is unavailable
    [gif] The GIF is unavailable
    [music] The music is unavailable
    [voice] The voice message is unavailable
    [round] The round message is unavailable
   *[document] The document is unavailable
}
media-ready = { $kind ->
    [photo] Photo ready
    [video] Video ready
    [gif] GIF ready
    [music] Music ready
    [voice] Voice message ready
    [round] Round message ready
   *[document] Document ready
}

## The profile picture viewer: a small preview first, the full picture as it
## downloads.

# The viewer's window title. $title is the chat's or person's name.
media-profile-picture-title = Profile picture, { $title }
media-profile-picture-description = A preview is shown immediately while the full picture downloads
# The name of the download progress bar.
media-profile-picture-progress = Full profile picture download
media-profile-picture-cancel = Cancel profile picture download
media-profile-picture-cancel-description = Cancels the full-resolution download; the preview remains available
media-profile-picture-opened = Profile picture preview opened; downloading the full picture
media-profile-picture-low-resolution = Showing a low-resolution preview; downloading full picture
media-profile-picture-downloading = Downloading profile picture…
media-profile-picture-downloading-full = Downloading full profile picture
# $percent is how much has arrived: a whole number from 0 to 100, already
# written out in digits. The percent sign is the sentence's, placed as the
# language writes it ("57%"; Turkish "%57").
media-profile-picture-downloading-percent = Downloading full profile picture, { $percent }%
media-profile-picture-downloading-full-resolution = Downloading the full-resolution profile picture…
media-profile-picture-unavailable = The full profile picture is unavailable
media-profile-picture-download-failed = Could not download the full profile picture
media-profile-picture-ready = Full profile picture ready
media-profile-picture-download = Download full profile picture
media-profile-picture-cancelled-status = Full picture download cancelled; preview remains available
media-profile-picture-cancelled = Profile picture download cancelled
media-profile-picture-too-large = This profile picture is too large to show safely
media-profile-picture-full = Full-resolution profile picture
media-profile-picture-small-description = Small profile picture preview; full resolution is downloading
media-profile-picture-small-status = Showing the small profile picture; downloading full picture

## Opening and saving files outside Lingram.

media-picture-too-large = This picture is too large or unusual to show here. Opening it in your image viewer instead.
# Said when the user declines to open a risky file.
media-not-opened = Not opened
media-opened-externally = Opened in your default application
media-no-application = No application on this system can open that file
media-file-unavailable = The file is unavailable
# The title of the file chooser that saves a message's media.
media-save-as = Save as
# Said when a file downloaded for saving is complete, before the dialog.
media-save-choose = Choose where to save it
media-location-not-writable = That location cannot be written to
# $path is the whole path of the saved file.
media-saved-as = Saved as { $path }
# Said instead when the sandbox cannot learn the folder's real path; $name is
# the saved file's name.
media-saved-in-chosen-folder = Saved as { $name } in the folder you chose
# $error is the system's own description of the failure.
media-save-failed = Could not save the file: { $error }

## The video and audio players.

# Said, and shown on the play button, when playback reaches the end.
media-finished = Finished
# The word painted on the play button while something plays.
media-pause = Pause
# The word painted on the play button while playback is paused.
media-play = Play
media-pause-video = Pause video
media-play-video = Play video
media-finished-video = Finished video
media-pause-audio = Pause audio
media-play-audio = Play audio
media-finished-audio = Finished audio
# The play button's name while the file is still being opened.
media-loading-video = Loading video
media-loading-audio = Loading audio
# The names of the position sliders.
media-video-position = Video position
media-audio-position = Audio position
# Shown under the slider. $position and $duration are times such as 1:05.
media-elapsed = { $position } of { $duration }
# Said once the length is known. $duration is a time such as 1:05.
media-playing-duration = Playing, { $duration }
media-playback-speed = Playback speed
media-open-externally = Open in your media player
media-mpv-video-failed = libmpv could not play this video; trying GStreamer
media-mpv-audio-failed = libmpv could not play this audio; trying GStreamer
media-mpv-unavailable = libmpv is unavailable; using GStreamer for media playback

## When GStreamer cannot decode a file.

# How many decoders GStreamer reported missing; read into media-missing-plugins.
media-missing-decoders = { $count ->
    [one] a required decoder
   *[other] { $count } required decoders
}
# Used in media-missing-plugins when GStreamer did not say what is missing.
media-missing-decoder-unknown = an audio or video decoder
# $detail is what is missing: media-missing-decoders, media-missing-decoder-unknown,
# or GStreamer's own names for the missing parts, separated by commas.
# $arch_package and $debian_package are the codec package's names on those
# systems, which the user types to install it: they are never translated.
media-missing-plugins = This file needs { $detail }, which GStreamer does not have. Install the GStreamer libav codec package: { $arch_package } on Arch, or { $debian_package } on Debian and Ubuntu. Opening it in your media player instead.
media-cannot-play = This app cannot play that file. Opening it in your media player instead.

## The voice message player and recorder.

voice-playback-unavailable = Audio playback is unavailable on this system
voice-invalid-path = The audio file has an invalid local path
voice-could-not-play = This audio could not be played
voice-recording-unavailable = Recording is unavailable on this system
# $error is the system's own description of the failure.
voice-recording-folder-failed = Could not prepare the recording folder: { $error }
voice-no-recorder = This system has no working audio recorder
voice-microphone-failed = The microphone could not be started
voice-nothing-recorded = Nothing was recorded
# The recorder never confirmed the end of the file, so it would not play.
voice-recording-incomplete = The recording could not be finished, so it was not sent
# Said at once when the microphone fails during a recording, which is
# then thrown away.
voice-recording-interrupted = Recording stopped: the microphone stopped working. Nothing was sent

## Audio devices.

# The name given to a sound card or headset that reports no name of its own.
audio-device-unnamed = Audio device

## Sending a location typed as coordinates.

attach-location-heading = Send a location
attach-location-body = Type the place's latitude and longitude in decimal degrees, for example 41.0082 and 28.9784.
attach-location-latitude = Latitude
attach-location-longitude = Longitude
attach-location-send = Send location
attach-location-sent = Location sent
attach-location-failed = The location could not be sent: { $error }
attach-location-latitude-missing = Type the latitude
attach-location-latitude-invalid = The latitude is not a number of degrees
attach-location-latitude-range = The latitude must be between -90 and 90
attach-location-longitude-missing = Type the longitude
attach-location-longitude-invalid = The longitude is not a number of degrees
attach-location-longitude-range = The longitude must be between -180 and 180
