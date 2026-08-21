window.UploadView = {
    init() {
        if (!Auth.currentUser || !Auth.currentUser.is_publisher) {
            document.getElementById('main-content').innerHTML = '<p>Unauthorized.</p>';
        }
    },
    
    async submit(form) {
        try {
            await API.post('/tracks', {
                title: form.title.value,
                artist_name: form.artist_name.value,
                audio_url: form.audio_url.value,
                cover_url: form.cover_url.value || null,
                genre: form.genre.value || null
            });
            alert('Track uploaded successfully!');
            form.reset();
            Router.navigate('/');
        } catch (e) {
            alert(e.message);
        }
    }
};
