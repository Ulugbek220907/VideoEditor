window.PlaylistView = {
    playlist: null,
    tracks: [],

    async init() {
        const urlParams = new URLSearchParams(window.location.search);
        const id = urlParams.get('id');
        if(!id) return Router.navigate('/');

        try {
            this.playlist = await API.get(`/playlists/${id}`);
            const pts = await API.get(`/playlists/${id}/tracks`);
            this.tracks = pts.map(pt => pt.track);
            this.render();
        } catch(e) {
            console.error(e);
            document.getElementById('main-content').innerHTML = '<p>Playlist not found.</p>';
        }
    },

    render() {
        document.getElementById('playlist-header').innerHTML = `
            <img src="${this.playlist.cover_url || '/placeholder.png'}" style="width: 200px; height: 200px; object-fit: cover; box-shadow: 0 4px 10px rgba(0,0,0,0.5);">
            <div>
                <p style="text-transform: uppercase; font-size: 12px;">Playlist</p>
                <h1 style="font-size: 48px; margin-bottom: 10px;">${this.playlist.name}</h1>
            </div>
        `;

        const tbody = document.getElementById('playlist-tracks-body');
        tbody.innerHTML = this.tracks.map((track, i) => `
            <tr>
                <td>${i + 1}</td>
                <td>
                    <div style="display:flex; align-items:center; gap:10px;">
                        <img src="${track.cover_url || '/placeholder.png'}" style="width: 40px; height: 40px;">
                        ${track.title}
                    </div>
                </td>
                <td>${track.artist_name}</td>
                <td>
                    <button class="btn btn-secondary" onclick='Player.playTrack(${JSON.stringify(track).replace(/'/g, "&apos;")})'>Play</button>
                    ${this.playlist.owner_id === Auth.currentUser?.id ? 
                        `<button class="btn btn-secondary" onclick="PlaylistView.removeTrack(${track.id})">Remove</button>` : ''}
                </td>
            </tr>
        `).join('');
    },

    playAll() {
        if(this.tracks.length > 0) {
            Player.playTrack(this.tracks[0], this.tracks);
        }
    },

    async removeTrack(trackId) {
        if(confirm("Remove track?")) {
            await API.delete(`/playlists/${this.playlist.id}/tracks/${trackId}`);
            this.init();
        }
    }
};
