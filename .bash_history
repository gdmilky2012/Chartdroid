cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git merge --abort
git add .
git commit -m "v0.6.6 bersih"
git push --force
cd ~/storage/downloads/ChartDroid
grep -rn "^<<<<<<<\|^>>>>>>>" app | head
git status | head -20
cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git add .
git commit -m "v0.6.7"
git push
cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git add .
git commit -m "v0.6.8"
git push
cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git add .
git commit -m "v0.6.9"
git push
cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git add .
git commit -m "v0.7.0"
git push
cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git add .
git commit -m "v0.7.1"
git push
cd ~/storage/downloads
unzip -o ChartDroid.zip
cd ChartDroid
git add .
git commit -m "v0.7.2"
git push
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git init
git branch -M main
git remote remove origin
git remote add origin https://github.com/gdmilky2012/PaintDroid.git
git add .
git commit -m "v0.5"
git push -u origin main --force
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git add .
git commit -m "v0.6"
git push --force
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git init
git branch -M main
git remote remove origin
git remote add origin https://github.com/gdmilky2012/PaintDroid.git
git add .
git commit -m "v0.6"
git push -u origin main --force
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git add .
git commit -m "v0.7"
git push --force
GIT_DISCOVERY_ACROSS_FILESYSTEM
git add .
git init
git branch -M main
git add .
git commit -m "v0.7"
git push --force
git remote add origin https://github.com/gdmilky2012/PaintDroid.git
git push --force
git push --set-upstream origin main
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git add .
git commit -m "v0.7"
git push --force
git push
git push --set-upstream origin main
git push --force
push.autoSetupRemote
git help config
'git help config'
git push --set-upstream origin main
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git init
git branch -M main
git remote remove origin
git remote add origin https://github.com/gdmilky2012/PaintDroid.git
git add .
git commit -m "v0.7"
git push -u origin main --force
cd ~/storage/downloads
unzip -o PaintDroid.zip
cd PaintDroid
git add .
git commit -m "v0.8"
git branch -M main
git init
git remote add origin https://github.com/gdmilky2012/PaintDroid.git
git add .
git branch -M main
git commit -m "v0.8"
git push -u origin main --force
cd ~ && rm -rf ~/zcblive-v6 && unzip -oq ~/storage/downloads/zcblive-v6.zip -d ~
cp -r ~/zcblive-v6/. ~/zcblive-android/
cd ~/zcblive-android && git add -A && git commit -m "Diagnosa iOS" && git push
