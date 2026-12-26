# Privacy policy of LTF Folder Sync

Last changed: 26 December 2026

LTF Folder Sync is a free, open-source Windows app that syncs folders and shows cloud accounts as drives. It runs only on your PC. There is no server of the author, no account with the author, and no analytics, advertising, or tracking.

## What the app uses

- **Your files** in the accounts, shares, and folders you add: it lists, reads, creates, changes, and deletes them to do the syncs and drives you set up.
- **Your account name or email address**, to show which account is which.
- **Sign-in tokens and passwords** of your accounts, to stay signed in.

## Where it goes

- Files are sent only between your PC and the places you chose. If you sync one service with another, files from the first are copied to the second.
- Settings, a list of recent activity with file names, and files that are open or waiting in a drive are kept on your PC. Sign-in tokens and passwords are encrypted for your Windows user. Files that a sync deletes or replaces on your PC or on a share are kept for 30 days in a folder named `.LTF Folder Sync` inside the synced folder.
- The app asks GitHub for new versions. GitHub sees your IP address then, as with any web page.
- The author receives none of this. Nothing is sold, shared with anyone else, used for advertising, or used to train AI models.

## Google Drive

The app asks for access to all files in your Google Drive, because you can choose any folder for a sync or a drive. It uses this access only for the syncs and drives you set up.

The use of information received from Google APIs by LTF Folder Sync adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

## Ending it

- Remove an account on the Accounts page of the app to stop using it there.
- Take back the access at the service itself, for Google at [myaccount.google.com/connections](https://myaccount.google.com/connections).
- To delete what the app keeps on your PC, close it and delete `%APPDATA%\LTF\LTF Folder Sync` and `%LOCALAPPDATA%\LTF\LTF Folder Sync`. Files in the second one may still wait for their upload.

## Questions

Open an issue at [github.com/LatinoF/LTF-Folder-Sync](https://github.com/LatinoF/LTF-Folder-Sync/issues). Changes to this policy are published on this page.
