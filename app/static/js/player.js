const Player = {
    audio: document.getElementById('audio-element'),
    container: document.getElementById('bottom-player'),
    playPauseBtn: document.getElementById('btn-play-pause'),
    progressBar: document.getElementById('progress-bar'),
    volumeBar: document.getElementById('volume-bar'),
    timeCurrent: document.getElementById('time-current'),
    timeTotal: document.getElementById('time-total'),
    
    queue: [],
    currentIndex: -1,

    init() {
        this.audio.addEventListener('timeupdate', () => this.updateProgress());
        this.audio.addEventListener('ended', () => this.next());
        this.audio.addEventListener('loadedmetadata', () => {
            this.timeTotal.textContent = this.formatTime(this.audio.duration);
        });

        this.playPauseBtn.addEventListener('click', () => this.togglePlay());
        
        this.progressBar.addEventListener('input', (e) => {
            const time = (e.target.value / 100) * this.audio.duration;
            this.audio.currentTime = time;
        });

        this.volumeBar.addEventListener('input', (e) => {
            this.audio.volume = e.target.value / 100;
        });

        document.getElementById('btn-prev').addEventListener('click', () => this.prev());
        document.getElementById('btn-next').addEventListener('click', () => this.next());
    },

    playTrack(track, queue = null) {
        if (queue) {
            this.queue = queue;
            this.currentIndex = this.queue.findIndex(t => t.id === track.id);
        } else {
            this.queue = [track];
            this.currentIndex = 0;
        }

        this.loadCurrentTrack();
    },

    loadCurrentTrack() {
        if(this.currentIndex < 0 || this.currentIndex >= this.queue.length) return;
        
        const track = this.queue[this.currentIndex];
        
        document.getElementById('player-title').textContent = track.title;
        document.getElementById('player-artist').textContent = track.artist_name;
        document.getElementById('player-cover').src = track.cover_url || '/placeholder.png';
        
        this.audio.src = track.audio_url;
        this.container.classList.remove('hidden');
        this.audio.play();
        this.playPauseBtn.innerHTML = '&#10074;&#10074;'; // Pause icon
        
        // Record play history
        if (Auth.currentUser) {
            API.post(`/tracks/${track.id}/play`).catch(e => console.error(e));
        }
    },

    togglePlay() {
        if (!this.audio.src) return;
        
        if (this.audio.paused) {
            this.audio.play();
            this.playPauseBtn.innerHTML = '&#10074;&#10074;';
        } else {
            this.audio.pause();
            this.playPauseBtn.innerHTML = '&#9658;';
        }
    },

    prev() {
        if (this.audio.currentTime > 3) {
            this.audio.currentTime = 0;
        } else if (this.currentIndex > 0) {
            this.currentIndex--;
            this.loadCurrentTrack();
        }
    },

    next() {
        if (this.currentIndex < this.queue.length - 1) {
            this.currentIndex++;
            this.loadCurrentTrack();
        }
    },

    updateProgress() {
        if(!this.audio.duration) return;
        const percent = (this.audio.currentTime / this.audio.duration) * 100;
        this.progressBar.value = percent;
        this.timeCurrent.textContent = this.formatTime(this.audio.currentTime);
    },

    formatTime(seconds) {
        const min = Math.floor(seconds / 60);
        const sec = Math.floor(seconds % 60);
        return `${min}:${sec < 10 ? '0' : ''}${sec}`;
    }
};
